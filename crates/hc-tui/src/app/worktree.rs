//! The worktree actions (issue #129): `new_worktree`/`open_worktree`
//! keybinds and their context-menu rows open the reference's overlays;
//! git runs through the store's `machine.exec` sequences and the new
//! checkout opens as an unnamed workspace that nests under its repo by
//! checkout facts. The remove action lives in `worktree_remove`.
//!
//! Derived from herdr src/client/shell/worktrees.rs (Apache-2.0); the
//! open-or-focus choice and the unnamed space follow herdr-app
//! `defaults/mods/worktree/main.js` (Apache-2.0).

use super::*;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellSnapshot};
use crate::chrome::worktree::{WorktreeCreate, WorktreeOpen, WorktreeOpenEntry, WorktreeOverlay};
use crate::chrome::worktree_render::{accept_branch, sync_create_path};
use crate::input::KeybindAction;
use crate::operations::{Action, WorktreeKind};

/// What a worktree step is: a store error routes to the overlay when one
/// is open, else to an Unavailable notice.
#[derive(Clone, Copy)]
pub(super) enum WorktreePending {
    Prepare,
    Add,
    Remove,
}

/// The worktree step in flight. The store answers in submit order, so
/// `seq` (the count of actions submitted when it went out) ties an
/// outcome or error to this step and no other.
pub(super) struct WorktreeStep {
    pub kind: WorktreePending,
    pub seq: u64,
}

/// Where a worktree action started: the core, the endpoint whose
/// workspace it targets and the machine that workspace runs on.
/// Workspace ids are only unique within their endpoint, and a core
/// change invalidates every path and terminal address the action
/// collected. The machine is resolved once: a later lookup could miss a
/// workspace that vanished and read as the local host (`None`).
pub(super) struct WorktreeOrigin {
    pub core: String,
    pub endpoint: ClientEndpointId,
    pub machine: Option<String>,
}

impl App {
    /// The keybind entry: the focused workspace, like the reference's
    /// `begin_worktree_action`.
    pub(super) fn begin_worktree_action(&mut self, action: KeybindAction) {
        let Some(workspace_id) = self.projection.snapshot.focused_workspace_id.clone() else {
            self.show_notice("Unavailable", "Worktree actions need a focused workspace");
            return;
        };
        self.begin_worktree_action_for(action, &workspace_id);
    }

    /// The context-menu entry targets an explicit workspace. New/open
    /// start from the repo parent; remove only applies to a linked
    /// worktree (the reference's gates, herdr-app's linked-only rule).
    pub(super) fn begin_worktree_action_for(&mut self, action: KeybindAction, workspace_id: &str) {
        if self.worktree.is_some() || self.worktree_pending.is_some() {
            return;
        }
        let Some(core) = self.view.core.as_ref().map(|c| c.id.clone()) else {
            self.show_notice("Unavailable", "Worktree actions need a connected core");
            return;
        };
        let endpoint = self.projection.active_endpoint_id.clone();
        let kind = match action {
            KeybindAction::NewWorktree => WorktreeKind::New,
            KeybindAction::OpenWorktree => WorktreeKind::Open,
            KeybindAction::RemoveWorktree => WorktreeKind::Remove,
            _ => return,
        };
        let Some(workspace) = self
            .endpoint_snapshot(&endpoint)
            .and_then(|s| s.workspaces.iter().find(|w| w.workspace_id == workspace_id))
        else {
            self.show_notice("Unavailable", "The workspace is no longer there");
            return;
        };
        let linked = workspace
            .worktree
            .as_ref()
            .is_some_and(|w| w.is_linked_worktree);
        match kind {
            WorktreeKind::New | WorktreeKind::Open if linked => {
                self.show_notice(
                    "Unavailable",
                    "New and open worktree actions start from the repo parent workspace.",
                );
                return;
            }
            WorktreeKind::Remove if !linked => {
                self.show_notice(
                    "Unavailable",
                    "This workspace is not a linked worktree checkout.",
                );
                return;
            }
            _ => {}
        }
        let folder = self.workspace_folder(&endpoint, workspace_id);
        if folder.is_empty() {
            self.show_notice(
                "Unavailable",
                "Worktree actions need the workspace's folder",
            );
            return;
        }
        let machine = self.workspace_machine_in(Some(&endpoint), workspace_id);
        // No wait from an earlier action carries over.
        self.worktree_remove_wait = None;
        self.worktree_origin = Some(WorktreeOrigin {
            core,
            endpoint,
            machine: machine.clone(),
        });
        self.submit_worktree_step(
            WorktreePending::Prepare,
            Action::WorktreePrepare {
                kind,
                workspace_id: workspace_id.to_owned(),
                machine,
                folder,
                directory: self.shell.worktree_directory.clone(),
                home: self.branch.home.clone(),
            },
        );
    }

    /// Submit one worktree step and mark it in flight. A refused submit
    /// never produces an outcome, so the busy state clears at once —
    /// otherwise the pending marker blocks every later worktree action
    /// and the busy overlay swallows Esc. A step never goes out on a
    /// core other than the one the action started on.
    pub(super) fn submit_worktree_step(
        &mut self,
        pending: WorktreePending,
        action: Action,
    ) -> bool {
        let origin_core = self.worktree_origin.as_ref().map(|o| o.core.as_str());
        if !origin_core.is_some_and(|core| self.core_is_current(core)) {
            self.cancel_worktree("Core changed; reopen the worktree action");
            return false;
        }
        let submitted = self.try_submit_action(action);
        if submitted {
            self.worktree_pending = Some(WorktreeStep {
                kind: pending,
                seq: self.actions_submitted,
            });
        } else {
            self.release_worktree_busy();
        }
        submitted
    }

    /// Drop every in-flight worktree marker and reopen the overlay's
    /// input: no outcome is coming for them.
    pub(super) fn release_worktree_busy(&mut self) {
        self.worktree_pending = None;
        self.worktree_remove_wait = None;
        match &mut self.worktree {
            Some(WorktreeOverlay::Create(create)) => create.creating = false,
            Some(WorktreeOverlay::Open(open)) => open.opening = false,
            Some(WorktreeOverlay::Remove(remove)) => remove.removing = false,
            None => {}
        }
    }

    /// The user leaves the overlay: it, the remove wait and the origin
    /// go together, so a timed-out wait never carries to another
    /// workspace's action.
    pub(super) fn dismiss_worktree(&mut self) {
        self.worktree = None;
        self.worktree_remove_wait = None;
        self.worktree_origin = None;
    }

    /// Take the step in flight when `seq` answers it; false for an
    /// outcome nobody waits for (a cancelled action's late answer).
    pub(super) fn take_worktree_step(&mut self, seq: u64) -> bool {
        self.worktree_pending
            .take_if(|step| step.seq == seq)
            .is_some()
    }

    /// End the action: the overlay, every busy marker and the origin go,
    /// and the notice says why.
    pub(super) fn cancel_worktree(&mut self, reason: &str) {
        self.worktree = None;
        self.worktree_pending = None;
        self.worktree_remove_wait = None;
        self.worktree_origin = None;
        self.show_notice("Action unavailable", reason);
    }

    /// A core change ends a running worktree action: the facts, paths and
    /// terminal addresses it holds belong to the old core. Runs on every
    /// publish.
    pub(super) fn fence_worktree_core(&mut self) {
        let Some(origin) = &self.worktree_origin else {
            return;
        };
        let active = self.worktree.is_some() || self.worktree_pending.is_some();
        match self.view.core.as_ref() {
            Some(core) if core.id != origin.core => {
                if active {
                    self.cancel_worktree("Core changed; the worktree action was cancelled");
                } else {
                    self.worktree_origin = None;
                }
            }
            _ => {
                if !active {
                    self.worktree_origin = None;
                }
            }
        }
    }

    /// The origin's endpoint snapshot, while the action runs.
    pub(super) fn origin_snapshot(&self) -> Option<&ClientShellSnapshot> {
        self.endpoint_snapshot(&self.worktree_origin.as_ref()?.endpoint)
    }

    /// The folder the action starts from: the workspace's first
    /// terminal's live folder, else where the workspace was made
    /// (herdr-app `place`). Read from the origin endpoint only.
    fn workspace_folder(&self, endpoint: &ClientEndpointId, workspace_id: &str) -> String {
        let Some(snapshot) = self.endpoint_snapshot(endpoint) else {
            return String::new();
        };
        // The selected pane first, like the branch probe: the folder the
        // sidebar's branch came from is the one the action resolves.
        let selected = self.focused.as_deref();
        let mut panes: Vec<_> = snapshot
            .panes
            .iter()
            .filter(|p| p.workspace_id == workspace_id)
            .collect();
        panes.sort_by_key(|p| Some(p.pane_id.as_str()) != selected);
        for pane in panes {
            if let Some(term) = self.view.inventory.get(&pane.pane_id)
                && let Some(folder) = crate::workspace_branch::folder(term)
            {
                return folder.to_owned();
            }
        }
        snapshot
            .workspaces
            .iter()
            .find(|w| w.workspace_id == workspace_id)
            .map(|w| w.new_workspace_cwd.clone())
            .unwrap_or_default()
    }

    /// The workspace showing a checkout: an exact checkout-root match
    /// first, else the first workspace whose terminal works inside it.
    /// ceiling: herdr-app's deepest-checkout rule is approximated by the
    /// exact match; nested checkouts opened side by side upgrade this to
    /// a longest-prefix walk.
    fn workspace_at_checkout(&self, path: &str, machine: Option<&str>) -> Option<String> {
        let inside = |folder: &str| folder == path || folder.starts_with(&format!("{path}/"));
        let mut fallback = None;
        for endpoint in &self.projection.endpoints {
            let Some(snapshot) = endpoint.snapshot.as_deref() else {
                continue;
            };
            for workspace in &snapshot.workspaces {
                if self
                    .workspace_machine_in(Some(&endpoint.endpoint_id), &workspace.workspace_id)
                    .as_deref()
                    != machine
                {
                    continue;
                }
                if workspace
                    .checkout
                    .as_ref()
                    .is_some_and(|c| c.repo_root == path)
                {
                    return Some(workspace.workspace_id.clone());
                }
                if fallback.is_none()
                    && snapshot
                        .panes
                        .iter()
                        .filter(|p| p.workspace_id == workspace.workspace_id)
                        .any(|p| {
                            self.view
                                .inventory
                                .get(&p.pane_id)
                                .and_then(crate::workspace_branch::folder)
                                .is_some_and(inside)
                        })
                {
                    fallback = Some(workspace.workspace_id.clone());
                }
            }
        }
        fallback
    }

    /// Prepare facts landed: open the overlay they feed.
    pub(super) fn on_worktree_prepared(
        &mut self,
        core: &str,
        workspace_id: &str,
        prep: crate::operations::WorktreePrep,
    ) {
        if self.worktree_outcome_stale(core) {
            return;
        }
        // Another modal took the surface while git ran.
        if self.dialog.is_some() || self.navigator.is_some() || self.settings.is_some() {
            return;
        }
        // The workspace the action started from is gone: nothing left to
        // open from or to remove. Never fall back to the local host.
        let gone = self.origin_snapshot().is_none_or(|snapshot| {
            !snapshot
                .workspaces
                .iter()
                .any(|w| w.workspace_id == workspace_id)
        });
        let machine = self
            .worktree_origin
            .as_ref()
            .and_then(|origin| origin.machine.clone());
        if gone {
            self.cancel_worktree("The workspace is no longer there");
            return;
        }
        match prep.kind {
            WorktreeKind::New => {
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_micros().min(u128::from(u64::MAX)) as u64)
                    .unwrap_or(0);
                let branch = crate::worktree::generated_branch_slug(seed);
                let checkout_path =
                    crate::worktree::checkout_path(&prep.directory, &prep.facts.name, &branch);
                self.worktree = Some(WorktreeOverlay::Create(WorktreeCreate {
                    machine,
                    repo_name: prep.facts.name.clone(),
                    repo_root: prep.facts.main.clone(),
                    directory: prep.directory.clone(),
                    branch: crate::chrome::text_editor::TextEditor::new(&branch, true),
                    checkout_path,
                    error: None,
                    creating: false,
                }));
            }
            WorktreeKind::Open => {
                let entries: Vec<WorktreeOpenEntry> = prep
                    .entries
                    .iter()
                    .filter(|entry| !entry.is_bare && !entry.is_prunable)
                    .map(|entry| WorktreeOpenEntry {
                        path: entry.path.clone(),
                        branch: entry.branch.clone(),
                        is_linked_worktree: entry.path != prep.facts.main,
                        is_detached: entry.is_detached,
                        open_workspace_id: self
                            .workspace_at_checkout(&entry.path, machine.as_deref()),
                        label: entry
                            .branch
                            .clone()
                            .unwrap_or_else(|| prep.facts.name.clone()),
                    })
                    .collect();
                if entries.is_empty() {
                    self.show_notice("Unavailable", "No Git worktrees found for this repo.");
                    return;
                }
                self.worktree = Some(WorktreeOverlay::Open(WorktreeOpen {
                    machine,
                    entries,
                    selected: 0,
                    query: crate::chrome::text_editor::TextEditor::default(),
                    search_focused: false,
                    error: None,
                    opening: false,
                }));
            }
            // The remove confirmation opens with the safety warnings.
            WorktreeKind::Remove => self.open_remove_overlay(workspace_id, &prep),
        }
    }

    /// The checkout exists: open an unnamed workspace on it (herdr-app
    /// `create`/`open` — the space follows the checkout folder and nests
    /// under the repo).
    pub(super) fn on_worktree_added(&mut self, core: &str, path: &str, machine: Option<String>) {
        if self.worktree_outcome_stale(core) {
            return;
        }
        self.dismiss_worktree();
        self.open_worktree_workspace(machine, path);
    }

    fn open_worktree_workspace(&mut self, machine: Option<String>, path: &str) {
        match self.worktree_workspace_creation(machine.as_deref(), path) {
            Ok(creation) => self.submit_action(Action::Create(Box::new(creation))),
            Err(error) => self.show_notice("New workspace unavailable", &error),
        }
    }

    /// A store error for the worktree step in flight: the overlay's
    /// error line when one is open, else an Unavailable notice.
    pub(super) fn on_worktree_error(&mut self, kind: WorktreePending, error: &str) {
        match kind {
            WorktreePending::Prepare => self.show_notice("Unavailable", error),
            WorktreePending::Add => {
                if let Some(WorktreeOverlay::Create(create)) = &mut self.worktree {
                    create.creating = false;
                    create.error = Some(error.to_owned());
                }
            }
            WorktreePending::Remove => self.on_worktree_remove_error(error),
        }
    }

    pub(super) fn core_is_current(&self, core: &str) -> bool {
        self.view.core.as_ref().is_some_and(|c| c.id == core)
    }

    /// True when an outcome no longer belongs to the running action: it
    /// came from another core than the one the action started on, or the
    /// action was cancelled meanwhile. A live overlay and every busy
    /// marker go with a core mismatch.
    pub(super) fn worktree_outcome_stale(&mut self, core: &str) -> bool {
        match &self.worktree_origin {
            // Cancelled already (and told the user): drop the late outcome.
            None => true,
            Some(origin) if origin.core == core && self.core_is_current(core) => false,
            Some(_) => {
                self.cancel_worktree("Core changed; the worktree action was cancelled");
                true
            }
        }
    }

    pub(super) fn submit_worktree_create(&mut self) {
        let Some(WorktreeOverlay::Create(create)) = &mut self.worktree else {
            return;
        };
        if create.creating {
            return;
        }
        let branch = create.branch.trim().to_owned();
        if let Err(error) = crate::worktree::validate_branch(&branch) {
            create.error = Some(error);
            return;
        }
        accept_branch(&mut create.branch);
        sync_create_path(create);
        create.creating = true;
        create.error = None;
        let (machine, repo_root, path) = (
            create.machine.clone(),
            create.repo_root.clone(),
            create.checkout_path.clone(),
        );
        self.submit_worktree_step(
            WorktreePending::Add,
            Action::WorktreeAdd {
                machine,
                repo_root,
                path,
                branch,
            },
        );
    }

    pub(super) fn submit_worktree_open(&mut self) {
        let Some(WorktreeOverlay::Open(open)) = &mut self.worktree else {
            return;
        };
        if open.opening {
            return;
        }
        let Some(index) = open.selected_entry_index() else {
            return;
        };
        let entry = open.entries[index].clone();
        let machine = open.machine.clone();
        self.dismiss_worktree();
        if let Some(workspace_id) = entry.open_workspace_id {
            self.focus_workspace_by_id(machine.as_deref(), &workspace_id);
        } else {
            self.open_worktree_workspace(machine, &entry.path);
        }
    }

    /// Focus an existing workspace the way Navigate's Accept does.
    /// Workspace ids repeat across endpoints, so the lookup keeps to
    /// the machine the checkout lives on.
    fn focus_workspace_by_id(&mut self, machine: Option<&str>, workspace_id: &str) {
        let endpoint_id =
            self.projection
                .endpoints
                .iter()
                .find(|e| {
                    e.snapshot.as_deref().is_some_and(|s| {
                        s.workspaces.iter().any(|w| w.workspace_id == workspace_id)
                    }) && self
                        .workspace_machine_in(Some(&e.endpoint_id), workspace_id)
                        .as_deref()
                        == machine
                })
                .map(|e| e.endpoint_id.clone());
        let Some(endpoint_id) = endpoint_id else {
            return;
        };
        let target = crate::chrome::navigate::WorkspaceNavigationTarget {
            endpoint_id,
            workspace_id: workspace_id.to_owned(),
            boot_id: String::new(),
            generation: None,
        };
        if let Some(terminal) = self.workspace_terminal(&target) {
            self.focused = Some(terminal);
            self.sizing.authorize_local_focus();
            self.reveal_workspace(&target);
            self.shell_state.reveal_focused_workspace = true;
            self.refresh_projection();
            self.mark_active_seen();
        }
    }

    /// Enter/primary submits whichever overlay is open. Keys, paste and
    /// mouse routing live in `worktree_input`.
    pub(super) fn submit_worktree_overlay(&mut self) {
        match &self.worktree {
            Some(WorktreeOverlay::Create(_)) => self.submit_worktree_create(),
            Some(WorktreeOverlay::Open(_)) => self.submit_worktree_open(),
            Some(WorktreeOverlay::Remove(_)) => self.submit_worktree_remove(),
            None => {}
        }
    }
}
