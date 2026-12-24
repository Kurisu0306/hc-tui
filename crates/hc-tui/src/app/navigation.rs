// Derived from herdr src/client/shell/input.rs and composition.rs (Apache-2.0).
use super::*;

impl App {
    /// Dispatch navigation and M3a layout/tab operations. Deferred actions
    /// keep their reference bindings (documented in docs/parity.md).
    pub(super) fn on_action(&mut self, action: crate::input::KeybindAction, _width: u16) {
        use crate::input::KeybindAction as A;
        match action {
            A::Detach => self.quitting = true,
            A::Help => {
                self.help = true;
                self.help_state = crate::chrome::help::HelpState::default();
            }
            A::ReloadConfig => self.reload_config(),
            A::Update => self.open_update(),
            A::Machines => self.open_machines(),
            A::Settings => self.open_settings_overlay(),
            A::ToggleSidebar => {
                self.shell_state.sidebar_collapsed = !self.shell_state.sidebar_collapsed;
                self.sidebar_collapsed_manual = true;
                self.sizing.authorize_local_geometry();
                self.persist_chrome_preferences();
            }
            A::ToggleHibernate => {
                if let Some(pane_id) = self.focused.clone() {
                    self.toggle_hibernate_for(&pane_id);
                }
            }
            A::ToggleWorkerHelpers => self.toggle_focused_agent_helpers(),
            A::ToggleIdleAgents => self.toggle_idle_agent_group(),
            A::TogglePinAgent => self.toggle_focused_agent_pin(),
            A::TogglePinnedAgents => self.toggle_pinned_agent_group(),
            A::OpenNotificationTarget => self.focus_visible_notification(),
            A::CopyMode => {
                self.enter_copy_mode();
            }
            A::OpenNavigator => self.open_navigator_overlay(),
            A::WorkspacePicker => self.enter_workspace_picker(),
            // Workspace-level actions don't require a focused workspace to
            // exist (new_workspace is valid with an empty shell too).
            A::NewWorkspace => self.new_workspace(),
            A::NewWorktree | A::OpenWorktree | A::RemoveWorktree => {
                self.begin_worktree_action(action);
            }
            A::RenameWorkspace => self.rename_workspace(),
            A::CloseWorkspace => {
                if let Some(id) = self.projection.snapshot.focused_workspace_id.clone() {
                    self.close_workspace(&id);
                }
            }
            _ => self.layout_action(action),
        }
        self.sync_target();
    }

    /// Enter Navigate with the pending highlight on the focused
    /// workspace — `focused_navigation_target`. Shared by the keybind
    /// and the mobile switch button (the reference's one entry path).
    pub(super) fn enter_workspace_picker(&mut self) {
        self.before_navigate = self.focused.clone();
        self.mode = Mode::Navigate;
        self.prefix.reset();
        self.shell_state.mobile_switcher_scroll = 0;
        self.shell_state.reveal_mobile_workspace = false;
        // Refresh first so a focus set without a publish still
        // resolves (finding 12).
        self.refresh_projection();
        self.navigate_target = crate::chrome::navigate::focused_navigation_target(
            &self.projection.endpoints,
            &self.projection.active_endpoint_id,
        );
    }

    /// The workspace-navigation targets across all online endpoints —
    /// the sidebar-visible rows honoring collapse state.
    pub(super) fn navigate_targets(&self) -> Vec<WorkspaceNavigationTarget> {
        let mobile = self.area.0 <= self.shell.mobile_width_threshold;
        crate::chrome::navigate::workspace_navigation_targets(
            &self.projection.endpoints,
            self.shell_state.sidebar_collapsed,
            mobile,
            true,
            &self.shell_state.collapsed_groups,
            &self.shell_state.remote_collapsed_groups,
        )
    }

    /// The terminal a workspace target focuses — its active tab's first
    /// pane, else its first pane (`pane_id` is the route address).
    pub(super) fn workspace_terminal(&self, target: &WorkspaceNavigationTarget) -> Option<String> {
        let snap = self.target_snapshot(target)?;
        let ws = snap
            .workspaces
            .iter()
            .find(|w| w.workspace_id == target.workspace_id)?;
        self.tab_terminal(target, &ws.active_tab_id).or_else(|| {
            snap.panes
                .iter()
                .find(|p| p.workspace_id == ws.workspace_id)
                .map(|p| p.pane_id.clone())
        })
    }

    fn target_snapshot(
        &self,
        target: &WorkspaceNavigationTarget,
    ) -> Option<&crate::chrome::snapshot::ClientShellSnapshot> {
        self.projection
            .endpoints
            .iter()
            .find(|e| e.endpoint_id == target.endpoint_id)?
            .snapshot
            .as_deref()
    }

    /// The terminal a tab of a workspace target focuses on any machine —
    /// the tab's remembered focus from the shared layout, else its first
    /// pane; `None` when the tab has no pane.
    pub(super) fn tab_terminal(
        &self,
        target: &WorkspaceNavigationTarget,
        tab_id: &str,
    ) -> Option<String> {
        let snap = self.target_snapshot(target)?;
        let machine = match &target.endpoint_id {
            ClientEndpointId::Local => None,
            ClientEndpointId::Remote(machine) => Some(machine.as_str()),
        };
        let in_tab = |p: &&crate::chrome::snapshot::ClientShellPane| {
            p.tab_id == tab_id && p.workspace_id == target.workspace_id
        };
        let preferred = self
            .view
            .documents
            .get(&shared::key())
            .and_then(|d| crate::structure::Document::decode(d.value.clone()).ok())
            .and_then(|d| {
                d.tabs
                    .get(&crate::project::layout_key(machine, tab_id))
                    .and_then(|t| t.focused.clone())
            });
        if let Some(id) =
            preferred.filter(|id| snap.panes.iter().filter(in_tab).any(|p| &p.pane_id == id))
        {
            return Some(id);
        }
        snap.panes.iter().find(in_tab).map(|p| p.pane_id.clone())
    }

    /// `state.rs::reveal_workspace` — expand the highlighted
    /// workspace's collapsed group and position its sidebar entry
    /// on-screen (the reference's `workspace_scroll = pos.min(max)`).
    pub(super) fn reveal_workspace(&mut self, target: &WorkspaceNavigationTarget) {
        if self
            .shell_state
            .collapsed_endpoints
            .remove(&target.endpoint_id)
        {
            self.persist_chrome_preferences();
        }
        if target.endpoint_id.is_local() {
            self.shell_state
                .collapsed_groups
                .remove(&target.workspace_id);
        } else if let Some(groups) = self
            .shell_state
            .remote_collapsed_groups
            .get_mut(&target.endpoint_id)
        {
            groups.remove(&target.workspace_id);
        }
        // The reference scrolls directly only on the single-endpoint
        // desktop path; multi-endpoint/mobile reveal through the flag.
        let mobile = self.area.0 <= self.shell.mobile_width_threshold;
        if self.projection.endpoints.len() != 1 || mobile {
            return;
        }
        // Already on-screen: the hit map covers it, no scroll change.
        if self
            .hit_map
            .workspaces
            .iter()
            .any(|hit| hit.workspace_id == target.workspace_id)
        {
            return;
        }
        let position = self
            .projection
            .endpoints
            .iter()
            .find(|e| e.endpoint_id == target.endpoint_id)
            .and_then(|e| e.snapshot.as_deref())
            .and_then(|snapshot| {
                let groups = if target.endpoint_id.is_local() {
                    &self.shell_state.collapsed_groups
                } else {
                    self.shell_state
                        .remote_collapsed_groups
                        .get(&target.endpoint_id)
                        .unwrap_or(&self.shell_state.collapsed_groups)
                };
                crate::chrome::sidebar_render::workspace_entries(snapshot, groups)
                    .iter()
                    .position(|entry| {
                        snapshot.workspaces[entry.index].workspace_id == target.workspace_id
                    })
            });
        if let Some(position) = position {
            self.shell_state.workspace_scroll = position.min(self.hit_map.workspace_max_scroll);
        }
    }

    /// One Navigate outcome against the highlight.
    pub(super) fn on_navigate(&mut self, nav: input::Navigate) {
        use input::Navigate::*;
        let mobile = self.area.0 <= self.shell.mobile_width_threshold;
        match nav {
            Move(delta) => {
                let mut targets = self.navigate_targets();
                if let Some(index) = crate::chrome::navigate::move_index(
                    &targets,
                    self.navigate_target.as_ref(),
                    delta as isize,
                    mobile,
                ) {
                    let target = targets.swap_remove(index);
                    self.reveal_workspace(&target);
                    self.navigate_target = Some(target);
                    self.shell_state.reveal_navigation_workspace = true;
                    // The mobile switcher scrolls to the highlight too.
                    self.shell_state.reveal_mobile_workspace = mobile;
                }
            }
            // `1..9` selects the nth *active-endpoint* target and
            // commits like Enter — the reference's digit binding is
            // `SwitchWorkspace(index)` against the active snapshot's
            // navigation entries, exiting Navigate in one press.
            Select(index) => {
                let targets: Vec<_> = self
                    .navigate_targets()
                    .into_iter()
                    .filter(|t| t.endpoint_id == self.projection.active_endpoint_id)
                    .collect();
                if let Some(target) = targets.get(index).cloned() {
                    self.reveal_workspace(&target);
                    if crate::chrome::navigate::navigation_target_valid(
                        &self.projection.endpoints,
                        &target,
                    ) && let Some(terminal) = self.workspace_terminal(&target)
                    {
                        self.focused = Some(terminal);
                        self.sizing.authorize_local_focus();
                        self.refresh_projection();
                        self.mark_active_seen();
                        self.shell_state.reveal_focused_workspace = true;
                    }
                    self.navigate_target = None;
                    self.mode = Mode::Normal;
                }
            }
            Accept => {
                if self.navigate_target.as_ref().is_none_or(|target| {
                    !crate::chrome::navigate::navigation_target_valid(
                        &self.projection.endpoints,
                        target,
                    )
                }) {
                    self.show_notice(
                        "Endpoint unavailable",
                        "Workspace is no longer available; select a connected workspace",
                    );
                    return;
                }
                if let Some(target) = self.navigate_target.clone()
                    && crate::chrome::navigate::navigation_target_valid(
                        &self.projection.endpoints,
                        &target,
                    )
                    && let Some(terminal) = self.workspace_terminal(&target)
                {
                    self.focused = Some(terminal);
                    self.sizing.authorize_local_focus();
                    self.refresh_projection();
                    self.mark_active_seen();
                }
                self.navigate_target = None;
                self.mode = Mode::Normal;
            }
            Cancel => {
                self.navigate_target = None;
                self.focused = self.before_navigate.clone();
                self.sizing.authorize_local_focus();
                self.mode = Mode::Normal;
            }
        }
        self.sync_target();
    }

    /// A mobile-switcher row press — the reference's
    /// `ClientMobileTarget` dispatch. Supported dispatch: Machine picks
    /// the endpoint's first pane; Workspace/Tab pick their panes;
    /// Agent picks its pane; NewTab opens its dialog, NewWorkspace is deferred.
    /// A successful focus
    /// exits Navigate back to Terminal.
    pub(super) fn on_mobile_target(&mut self, target: &crate::chrome::render::ClientMobileTarget) {
        use crate::chrome::render::ClientMobileTarget as T;
        if let T::Menu(index) = target {
            use crate::input::KeybindAction as A;
            if let Some(action) = [A::Settings, A::Help, A::ReloadConfig, A::Detach].get(*index) {
                // Source mobile.rs suspends Navigate for every actionable
                // menu row, retaining the report-all keyboard flags while
                // an overlay is open; the switcher resumes once no overlay
                // remains (no overlay rows resume within the same event).
                self.mobile_switcher_suspended = true;
                self.on_action(*action, self.area.0);
            }
            return;
        }
        let pane = match target {
            T::Machine(endpoint_id) => self
                .projection
                .endpoints
                .iter()
                .find(|e| &e.endpoint_id == endpoint_id)
                .and_then(|e| e.snapshot.as_deref())
                .and_then(|s| s.panes.first())
                .map(|p| p.pane_id.clone()),
            T::Workspace {
                endpoint_id,
                workspace_id,
            } => {
                let nav = WorkspaceNavigationTarget {
                    endpoint_id: endpoint_id.clone(),
                    workspace_id: workspace_id.clone(),
                    boot_id: String::new(),
                    generation: None,
                };
                self.workspace_terminal(&nav)
            }
            T::Tab {
                endpoint_id,
                tab_id,
            } => self
                .projection
                .endpoints
                .iter()
                .find(|e| &e.endpoint_id == endpoint_id)
                .and_then(|e| e.snapshot.as_deref())
                .and_then(|s| s.panes.iter().find(|p| &p.tab_id == tab_id))
                .map(|p| p.pane_id.clone()),
            T::Agent {
                endpoint_id,
                pane_id,
            } => {
                self.unfold_agent_space_of(endpoint_id, pane_id);
                Some(pane_id.clone())
            }
            T::NewTab => {
                self.mode = Mode::Normal;
                self.navigate_target = None;
                self.new_tab();
                None
            }
            // Reference mobile.rs suspends the switcher while the action
            // (dialog or direct create) runs, then resumes on close.
            T::NewWorkspace => {
                self.mobile_switcher_suspended = true;
                self.new_workspace();
                None
            }
            // The switcher stays open on the lists it just widened.
            T::ShowAllAgentSpaces => {
                self.show_all_agent_spaces();
                None
            }
            T::Menu(_) => None,
        };
        if let Some(pane_id) = pane {
            if self.worker_popup_agent(&pane_id) {
                // A worker has no pane: leave the switcher and open it over
                // the current tab, keeping focus where it is.
                self.navigate_target = None;
                self.mode = Mode::Normal;
                self.open_worker(pane_id);
                return;
            }
            self.focused = Some(pane_id);
            self.sizing.authorize_local_focus();
            self.refresh_projection();
            self.mark_active_seen();
            self.navigate_target = None;
            self.mode = Mode::Normal;
            self.sync_target();
        }
    }

    /// Derived from herdr src/client/shell/state.rs (Apache-2.0).
    pub(super) fn resume_mobile_switcher_if_ready(&mut self) {
        let overlay = self.help
            || self.dialog.is_some()
            || self.worktree.is_some()
            || self.menu.is_some()
            || self.global_menu.is_some()
            || self.machines.is_some()
            || self.navigator.is_some()
            || self.settings.is_some();
        if self.mobile_switcher_suspended && !overlay {
            self.mobile_switcher_suspended = false;
            if self.projection.snapshot.focused_workspace_id.is_some() {
                self.mode = Mode::Normal;
                self.navigate_target = None;
            } else {
                self.mode = Mode::Navigate;
            }
        }
    }
}
