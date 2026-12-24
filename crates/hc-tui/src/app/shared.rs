//! Own-document writes and confirmed-version fencing, never foreign writes.
use super::*;
use crate::operations::{Action, Change, Edit, Outcome, Request, Store};
use hc_proto::watch::{DocKey, Document, Link, OpenRpc};

pub(super) fn key() -> DocKey {
    DocKey {
        machine: None,
        name: "hc-tui".into(),
    }
}

impl App {
    pub fn set_operations(&mut self, open: OpenRpc) {
        self.start_seen_worker(open.clone());
        self.start_reap_worker(open.clone());
        self.start_waiting_worker(open.clone());
        self.branch.start(open.clone());
        self.start_file_preview_worker(open.clone());
        self.operations = Some(Store::new(open));
    }

    pub(super) fn submit_action(&mut self, action: Action) {
        self.try_submit_action(action);
    }

    /// Whether the store took the action. A refusal shows its notice and
    /// no outcome ever arrives, so a caller holding busy state must
    /// release it.
    pub(super) fn try_submit_action(&mut self, action: Action) -> bool {
        if !matches!(self.view.link, Link::Online) || !matches!(self.view.rpc, Link::Online) {
            self.show_notice(
                "Layout unavailable",
                "A live inventory subscription is required",
            );
            return false;
        }
        let result = self
            .operations
            .as_ref()
            .ok_or_else(|| "Layout actions are unavailable".to_owned())
            .and_then(|store| {
                store.submit(Request {
                    core: self
                        .view
                        .core
                        .as_ref()
                        .map(|c| c.id.clone())
                        .unwrap_or_default(),
                    action,
                })
            });
        match result {
            Ok(()) => {
                self.pending_actions += 1;
                self.actions_submitted += 1;
                self.sizing.record_submit(self.actions_submitted);
                true
            }
            Err(error) => {
                self.show_notice("Action unavailable", &error);
                false
            }
        }
    }

    pub(super) async fn operation_result(
        store: &mut Option<Store>,
    ) -> Option<Result<Outcome, String>> {
        match store {
            Some(store) => store.results.recv().await,
            None => std::future::pending().await,
        }
    }

    pub(super) fn on_operation(&mut self, result: Option<Result<Outcome, String>>) {
        self.pending_actions = self.pending_actions.saturating_sub(1);
        // The store answers in submit order: this result belongs to the
        // action submitted `seq`-th.
        self.actions_completed += 1;
        let seq = self.actions_completed;
        // The remove wait needs the close to succeed as well as the
        // terminals to leave the inventory.
        if matches!(result, Some(Ok(_))) {
            self.on_worktree_close_done(seq);
        }
        if !matches!(result, Some(Ok(Outcome::Written(_))) | Some(Err(_)) | None) {
            self.sizing.complete_non_written(seq);
        }
        match result {
            Some(Ok(Outcome::Ran(terminal, created_ms))) => {
                self.on_popup_spawned(terminal, created_ms)
            }
            Some(Ok(Outcome::Put { terminal, path })) => self.on_image_put(&terminal, &path),
            Some(Ok(Outcome::Done)) => {}
            Some(Ok(Outcome::MachineConnected { core }))
                if self.view.core.as_ref().is_some_and(|c| c.id == core) =>
            {
                self.watcher.refresh_machines();
            }
            Some(Ok(Outcome::WorktreePrepared {
                core,
                workspace_id,
                prep,
            })) => {
                if self.take_worktree_step(seq) {
                    self.on_worktree_prepared(&core, &workspace_id, *prep);
                }
            }
            Some(Ok(Outcome::WorktreeAdded {
                core,
                path,
                machine,
            })) => {
                if self.take_worktree_step(seq) {
                    self.on_worktree_added(&core, &path, machine);
                }
            }
            Some(Ok(Outcome::WorktreeRemoveChecked { core })) => {
                if self.take_worktree_step(seq) {
                    self.on_worktree_remove_checked(&core);
                }
            }
            Some(Ok(Outcome::WorktreeRemoved { core })) => {
                if self.take_worktree_step(seq) {
                    self.on_worktree_removed(&core);
                }
            }
            Some(Ok(Outcome::WorktreeRemoveChanged {
                core,
                dirty,
                unpushed,
                submodules,
            })) => {
                if self.take_worktree_step(seq) {
                    self.on_worktree_remove_changed(&core, dirty, unpushed, submodules);
                }
            }
            Some(Ok(Outcome::Written(written)))
                if self
                    .view
                    .core
                    .as_ref()
                    .is_some_and(|c| c.id == written.core) =>
            {
                let current = self
                    .view
                    .documents
                    .get(&key())
                    .map(|d| d.version)
                    .unwrap_or(0);
                if written.version >= current {
                    let stored = Arc::new(Document {
                        value: serde_json::to_value(written.document).expect("finite layout"),
                        version: written.version,
                        ..Default::default()
                    });
                    self.layout_confirmed = Some((written.core.clone(), Arc::clone(&stored)));
                    self.view.documents_mut().insert(key(), stored);
                }
                self.sizing
                    .record_written(seq, written.core, written.local_effect);
                if let Some(terminal) = written.created {
                    let observed = self.view.inventory.get(&terminal);
                    self.command_overlay = Some(popup::CommandOverlay {
                        terminal,
                        created_ms: observed.map(|t| t.created_ms),
                        seen: observed.is_some(),
                    });
                }
                if let Some(warning) = written.herdr_app_warning {
                    self.show_notice("herdr-app registration skipped", &warning);
                }
            }
            Some(Err(error)) => {
                self.sizing.on_action_failed(seq);
                // A failed `terminal.run` leaves the pending popup armed
                // forever, swallowing input — clear it. A misattributed
                // error is recovered by float label rediscovery.
                self.popup_pending = None;
                // A login still waiting for that terminal will not get it.
                self.machine_login.take_if(|login| !login.started());
                if let Some(kind) = self
                    .worktree_pending
                    .take_if(|step| step.seq == seq)
                    .map(|step| step.kind)
                {
                    // This error answers the worktree step in flight: it
                    // lands in its overlay, or in an Unavailable notice
                    // while no overlay is open.
                    self.on_worktree_error(kind, &error);
                } else {
                    // The close during the remove wait failed; the
                    // confirmation would stay stuck otherwise. Any other
                    // action's error leaves the worktree flow alone.
                    if self
                        .worktree_remove_wait
                        .take_if(|wait| wait.close_seq == seq)
                        .is_some()
                        && let Some(crate::chrome::worktree::WorktreeOverlay::Remove(remove)) =
                            &mut self.worktree
                    {
                        remove.removing = false;
                        remove.error = Some(error.clone());
                    }
                    self.show_notice("Action failed", &error);
                }
            }
            None => {
                self.operations = None;
                self.pending_actions = 0;
                self.actions_submitted = 0;
                self.actions_completed = 0;
                self.sizing.on_worker_stopped();
                // No outcome will come for a worktree step in flight.
                self.release_worktree_busy();
                self.show_notice("Action failed", "The action worker stopped");
            }
            _ => {}
        }
        self.reconcile_published_view();
    }

    pub(super) fn retain_confirmed_layout(&mut self) {
        if let Some((core, stored)) = &self.layout_confirmed {
            if self.view.core.as_ref().is_none_or(|c| &c.id != core) {
                self.layout_confirmed = None;
                self.pending_actions = 0;
            } else if self
                .view
                .documents
                .get(&key())
                .is_none_or(|d| d.version < stored.version)
            {
                self.view.documents_mut().insert(key(), Arc::clone(stored));
            } else {
                self.layout_confirmed = None;
            }
        }
    }

    /// Every terminal's incarnation (`created_ms`), for an edit to tell a
    /// replacement from the terminal a closed marker names.
    pub(super) fn incarnations(&self) -> std::collections::BTreeMap<String, u64> {
        self.view
            .inventory
            .terminals()
            .iter()
            .map(|(id, t)| (id.clone(), t.created_ms))
            .collect()
    }

    pub(super) fn layout_edit(&self, change: Change) -> Option<Edit> {
        let snapshot = &self.projection.snapshot;
        let tab = snapshot.focused_tab_id.as_ref()?;
        let space = snapshot.focused_workspace_id.as_ref()?;
        let machine = self
            .focused
            .as_deref()
            .and_then(|s| s.split_once('/').map(|(m, _)| m));
        Some(Edit {
            tab: crate::project::layout_key(machine, tab),
            space: crate::project::layout_key(machine, space),
            fallback: self.projection.layouts.get(tab)?.root.clone()?,
            incarnations: self.incarnations(),
            change,
        })
    }

    pub(super) fn edit_layout(&mut self, change: Change) {
        if let Some(edit) = self.layout_edit(change) {
            self.submit_action(Action::Edit(edit));
        }
    }

    /// The machine that owns a workspace's panes, from whichever endpoint
    /// publishes them. `None` means the local machine.
    pub(super) fn workspace_machine(&self, workspace_id: &str) -> Option<String> {
        self.workspace_machine_in(None, workspace_id)
    }

    /// `workspace_machine` restricted to one endpoint: workspace ids are
    /// only unique within their endpoint, so a caller that already knows
    /// the endpoint must not read another's.
    pub(super) fn workspace_machine_in(
        &self,
        endpoint: Option<&crate::chrome::snapshot::ClientEndpointId>,
        workspace_id: &str,
    ) -> Option<String> {
        let endpoints = || {
            self.projection
                .endpoints
                .iter()
                .filter(move |e| endpoint.is_none_or(|want| &e.endpoint_id == want))
        };
        let by_pane = endpoints()
            .filter_map(|e| e.snapshot.as_deref())
            .flat_map(|s| &s.panes)
            .find(|p| p.workspace_id == workspace_id)
            .and_then(|p| p.pane_id.split_once('/').map(|(m, _)| m.to_owned()));
        by_pane.or_else(|| {
            endpoints()
                .filter_map(|e| e.snapshot.as_deref().map(|s| (&e.endpoint_id, s)))
                .find(|(_, s)| s.workspaces.iter().any(|w| w.workspace_id == workspace_id))
                .and_then(|(id, _)| match id {
                    crate::chrome::snapshot::ClientEndpointId::Remote(name) => Some(name.clone()),
                    crate::chrome::snapshot::ClientEndpointId::Local => None,
                })
        })
    }

    /// A layout edit on an explicit tab of an explicit workspace — the
    /// context-menu path, which may act without focusing the target first.
    /// Only the active endpoint publishes layout roots, so edits on remote
    /// workspaces degrade to a no-op rather than guessing machine keys.
    pub(super) fn layout_edit_on(
        &self,
        workspace_id: &str,
        tab_id: &str,
        change: Change,
    ) -> Option<Edit> {
        let machine = self.workspace_machine(workspace_id);
        Some(Edit {
            tab: crate::project::layout_key(machine.as_deref(), tab_id),
            space: crate::project::layout_key(machine.as_deref(), workspace_id),
            fallback: self.projection.layouts.get(tab_id)?.root.clone()?,
            incarnations: self.incarnations(),
            change,
        })
    }

    pub(super) fn edit_layout_on(&mut self, workspace_id: &str, tab_id: &str, change: Change) {
        if let Some(edit) = self.layout_edit_on(workspace_id, tab_id, change) {
            self.submit_action(Action::Edit(edit));
        }
    }

    pub(super) fn persist_focus(&mut self) {
        if self.operations.is_some()
            && let Some(focus) = self.focused.clone()
        {
            self.edit_layout(Change::Focus(focus));
        }
    }
}

#[cfg(test)]
#[path = "machine_connect_refresh_tests.rs"]
mod machine_connect_refresh_tests;
