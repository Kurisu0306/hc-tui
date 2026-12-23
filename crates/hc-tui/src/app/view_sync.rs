//! View synchronization: a watcher publish lands in `self.view`, then
//! the projection, focus fallbacks and pane targets reconcile against
//! it. Split from `mod.rs` at the publish/reproject seam.

use super::*;

/// The `reveal_focused_tab` trigger: the focused tab changed, or the
/// tab bar's id order did — compared lazily by id, without a single
/// `String` clone or `Vec` allocation.
fn tab_focus_or_order_changed(
    old: &crate::chrome::snapshot::ClientShellSnapshot,
    new: &crate::chrome::snapshot::ClientShellSnapshot,
) -> bool {
    old.focused_tab_id != new.focused_tab_id
        || !old
            .tabs
            .iter()
            .map(|tab| tab.tab_id.as_str())
            .eq(new.tabs.iter().map(|tab| tab.tab_id.as_str()))
}

impl App {
    /// Recompute the projection for the current focus — finding 12:
    /// `focused_*` snapshot ids must track the focus without waiting
    /// for the next watcher publish. A publish whose projection inputs
    /// are unchanged skips the rebuild but still runs the cheap
    /// post-steps (title, copy/float focus).
    pub(super) fn refresh_projection(&mut self) {
        if self.focused != self.last_focus {
            self.previous_pane = self.last_focus.clone();
            self.last_focus = self.focused.clone();
            // Every focus path — keys, clicks, the shared layout document
            // or another client — lands here, so the agents list follows
            // the focused pane from this one comparison.
            self.shell_state.reveal_focused_agent = true;
        }
        let opts = self.read_options();
        if !self
            .project_cache
            .is_unchanged_with(&self.view, self.focused.as_deref(), opts)
        {
            let new_projection =
                self.project_cache
                    .project_with(&self.view, self.focused.as_deref(), opts);
            let old_projection = std::mem::replace(&mut self.projection, new_projection);
            if tab_focus_or_order_changed(&old_projection.snapshot, &self.projection.snapshot) {
                self.shell_state.reveal_focused_tab = true;
            }
            self.presentation
                .project(&self.view, &mut self.projection, &self.waiting);
            self.sync_agent_status_clock(Instant::now());
            self.apply_branch_overlay();
            self.probe
                .projections
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        self.update_tab_status(Instant::now());
        self.update_window_title();
        // The reference's `apply_active_snapshot` copy arms: pane loss
        // unarms the mode, focus re-arms/disarms it.
        self.sync_copy_focus();
        // Focus settled: a worker popup belongs to the tab it opened over,
        // park the old owner's float, restore the new one's — before
        // `reconcile_popups` sees the publish.
        self.close_stale_worker_popup();
        self.sync_float_focus();
    }

    /// A watcher publish: refresh the projection + pane target policy.
    /// `watcher.view()` shares the publish's `Arc`s — the clone is a
    /// handful of refcount bumps, not a tree copy.
    pub(super) fn on_view(&mut self) {
        self.view = self.watcher.view();
        self.seen = self.view.version;
        self.retain_confirmed_layout();
        self.reconcile_published_view();
    }

    /// Everything `on_view` does after the view lands — split out so
    /// tests can publish a synthetic `self.view` through the same path.
    pub(super) fn reconcile_published_view(&mut self) {
        self.fence_chrome_core();
        self.sizing
            .fence_core(self.view.core.as_ref().map(|c| c.id.as_str()));
        self.apply_pending_local_effect();
        self.follow_shared_focus();
        self.focus_visible_worker_parent();
        // The dead pane's context survives the reprojection for the
        // fallback below — a transient inventory view can precede the
        // layout write that names the real successor.
        let previous_tab = self.projection.snapshot.focused_tab_id.clone();
        let previous_workspace = self.projection.snapshot.focused_workspace_id.clone();
        let previous_tab_panes: Vec<String> = previous_tab
            .as_ref()
            .map(|tab_id| {
                self.projection
                    .snapshot
                    .panes
                    .iter()
                    .filter(|p| &p.tab_id == tab_id)
                    .map(|p| p.pane_id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let focused_owned_exited = self
            .focused
            .clone()
            .is_some_and(|id| self.pane_was_locally_owned(&id) && self.exited_naturally(&id));
        let owned_pane_exited_in_tab = previous_tab_panes
            .iter()
            .any(|id| self.pane_was_locally_owned(id) && self.exited_naturally(id));
        // If the focused terminal fell out of the projected panes,
        // prefer a sibling in the same tab, then the same workspace —
        // never a global first pane that could ack another space's work.
        // Resolve it before the single finalizing refresh below; the
        // provisional `project` runs through the incremental cache so an
        // unchanged endpoint never re-reads its structure.
        if self.mode == Mode::Normal && self.focus_missing() {
            let opts = self.read_options();
            let provisional =
                (!self
                    .project_cache
                    .is_unchanged_with(&self.view, self.focused.as_deref(), opts))
                .then(|| {
                    self.project_cache
                        .preview_with(&self.view, self.focused.as_deref(), opts)
                });
            let panes = match &provisional {
                Some(p) => &p.snapshot.panes,
                None => &self.projection.snapshot.panes,
            };
            let fallback = panes
                .iter()
                .find(|p| previous_tab.as_ref() == Some(&p.tab_id))
                .or_else(|| {
                    panes
                        .iter()
                        .find(|p| previous_workspace.as_ref() == Some(&p.workspace_id))
                })
                .or_else(|| panes.first())
                .map(|p| p.pane_id.clone());
            if fallback != self.focused {
                let keep_local = focused_owned_exited
                    && fallback
                        .as_deref()
                        .is_some_and(|id| self.pane_was_locally_owned(id));
                if keep_local {
                    self.sizing.authorize_local_focus();
                } else if self.focused.is_some() || self.sizing.is_bootstrapped() {
                    self.sizing.mark_passive_focus();
                } else if fallback.is_some() {
                    self.sizing.mark_bootstrapped();
                }
                self.focused = fallback;
            }
        }
        if owned_pane_exited_in_tab {
            self.sizing.authorize_local_geometry();
        }
        // Probe bookkeeping precedes the reprojection so a fingerprint
        // the publish just invalidated cannot paint a stale Waiting.
        self.tick_waiting(Instant::now());
        self.tick_branch(Instant::now());
        // A core change ends a running worktree action; the remove wait
        // advances when a publish drops the closed terminals from the
        // inventory.
        self.fence_worktree_core();
        self.tick_worktree_remove(Instant::now());
        self.refresh_projection();
        self.apply_focus_request();
        // Focusing marks the active tab's panes seen — an idle agent
        // reports `Done` only while its workspace stayed background.
        self.mark_active_seen();
        self.sync_target();
        self.pane.on_view(&self.view);
        self.sizing
            .sync_ownership(&self.pane, &self.size_leases, &self.view);
        if let Some(popup) = self.popup.as_mut() {
            popup.pane.on_view(&self.view);
        }
        if let Some(peek) = self.peek.as_mut() {
            peek.pane.on_view(&self.view);
        }
        self.sync_observers();
        self.reconcile_popups();
        self.synthesize_alerts(Instant::now());
        self.share_seen();
        self.reap_exited();
        self.ensure_default_workspace();
    }

    /// Move focus off a live unplaced worker that nesting hides, climbing
    /// a worker chain to its nearest visible ancestor. The projection, not
    /// the bare parent link, decides visibility: a worker created before
    /// its parent can still be a visible fallback tab.
    pub(super) fn focus_visible_worker_parent(&mut self) {
        if !self.shell.nest_worker_terminals {
            return;
        }
        let Some(original) = self.focused.clone() else {
            return;
        };
        let Some(initial) = self.view.inventory.get(&original) else {
            return;
        };
        if initial.state == "finished"
            || initial.labels.contains_key("herdr.space")
            || initial.parent.is_none()
        {
            return;
        }
        let projection =
            self.project_cache
                .preview_with(&self.view, Some(&original), self.read_options());
        let mut current = original.clone();
        for _ in 0..16 {
            let Some(terminal) = self.view.inventory.get(&current) else {
                break;
            };
            if terminal.state == "finished" || terminal.labels.contains_key("herdr.space") {
                break;
            }
            if projection
                .snapshot
                .panes
                .iter()
                .any(|pane| pane.pane_id == current)
            {
                break;
            }
            let Some(parent) = terminal.parent.as_deref() else {
                break;
            };
            if !self.view.inventory.terminals().contains_key(parent) {
                break;
            }
            current = parent.to_owned();
        }
        if current != original {
            self.sizing.mark_passive_focus();
            self.focused = Some(current);
        }
    }

    /// `self.focused` fell out of the publish's projected panes — gone
    /// from the inventory, closed by the layout document, or a
    /// popup-owned terminal the projection never lists.
    pub(super) fn focus_missing(&mut self) -> bool {
        let Some(focused) = self.focused.clone() else {
            return true;
        };
        match self.view.inventory.get(&focused) {
            None => true,
            Some(term) => {
                if term.labels.contains_key(crate::app::popup::POPUP_LABEL) {
                    return true;
                }
                let own = self.project_cache.own_document(&self.view);
                if own.closed.get(&focused) == Some(&term.created_ms) {
                    return true;
                }
                // An exited pane stays "finished" in the inventory until it
                // is reaped, but the app layout has already dropped it.
                term.state == "finished"
                    && !self
                        .project_cache
                        .preview_with(&self.view, Some(&focused), self.read_options())
                        .snapshot
                        .panes
                        .iter()
                        .any(|pane| pane.pane_id == focused)
            }
        }
    }

    /// Whether `id` was locally owned for PTY sizing before the latest
    /// inventory publish pruned vanished terminals.
    fn pane_was_locally_owned(&self, id: &str) -> bool {
        self.sizing.owns(id)
            || self
                .pane
                .size_owned_grid()
                .is_some_and(|(target, _)| target == id)
            || self
                .size_leases
                .get(id)
                .and_then(pane::Pane::size_owned_grid)
                .is_some()
    }

    /// Whether `id` exited on its own (e.g. `Ctrl+D` / `exit`), rather than
    /// being closed via a layout-document tombstone from another client.
    fn exited_naturally(&mut self, id: &str) -> bool {
        let own = self.project_cache.own_document(&self.view);
        match self.view.inventory.get(id) {
            None => !own.closed.contains_key(id),
            Some(term) => term.state == "finished" && own.closed.get(id) != Some(&term.created_ms),
        }
    }

    /// Request a surface draw; Source acknowledges only displayed output.
    pub(super) fn mark_active_seen(&mut self) {
        // A focus request alone cannot acknowledge unseen output. Source only
        // acknowledges a matching surface after it has actually been drawn.
        self.sched.mark_dirty(Instant::now());
    }
}

#[cfg(test)]
#[path = "view_sync_tests.rs"]
mod tests;
