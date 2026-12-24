//! Pin toggles and normalized focus lookup for the opt-in `pinned` agents
//! panel section.

use super::*;
use crate::chrome::snapshot::ClientEndpointId;
use std::collections::HashSet;

impl App {
    fn pinned_agents_set(&self, endpoint_id: &ClientEndpointId) -> Option<&HashSet<String>> {
        if endpoint_id.is_local() {
            Some(&self.shell_state.pinned_agents)
        } else {
            self.shell_state.remote_pinned_agents.get(endpoint_id)
        }
    }

    fn pinned_agents_mut(&mut self, endpoint_id: &ClientEndpointId) -> &mut HashSet<String> {
        if endpoint_id.is_local() {
            &mut self.shell_state.pinned_agents
        } else {
            self.shell_state
                .remote_pinned_agents
                .entry(endpoint_id.clone())
                .or_default()
        }
    }

    pub(super) fn focused_agent_endpoint_and_pane(&self) -> Option<(ClientEndpointId, String)> {
        let (endpoint_id, target_pane_id) = match self.worker_popup_terminal() {
            Some(worker) => (Self::endpoint_of(worker), Some(worker.to_owned())),
            None => (
                self.projection.active_endpoint_id.clone(),
                self.projection
                    .snapshot
                    .focused_pane_id
                    .clone()
                    .or_else(|| self.focused.clone()),
            ),
        };
        target_pane_id.map(|pane_id| (endpoint_id, pane_id))
    }

    pub(super) fn effective_pin_target_for(
        &self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
    ) -> Option<String> {
        if !self.shell.pinned_agents || self.projection.snapshot.agent_view_label.is_some() {
            return None;
        }
        let snapshot = self.endpoint_snapshot(endpoint_id)?;
        let ordered =
            crate::chrome::agents::ordered_agent_pane_ids(snapshot, self.shell.agent_panel_sort);
        crate::chrome::agent_pins::effective_pin_target(
            snapshot,
            self.projection.snapshot.agent_view_label.as_deref(),
            &self.shell,
            &ordered,
            pane_id,
        )
    }

    /// Pin status for `pane_id`'s normalized pin target on `endpoint_id`, or
    /// `None` when pinning is disabled, filtered by an agent view, or `pane_id`
    /// is missing/non-agent.
    pub(super) fn is_pane_pin_target_pinned(
        &self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
    ) -> Option<bool> {
        let target = self.effective_pin_target_for(endpoint_id, pane_id)?;
        Some(
            self.pinned_agents_set(endpoint_id)
                .is_some_and(|set| set.contains(&target)),
        )
    }

    /// Pin status for the focused agent (or popup worker)'s normalized target,
    /// or `None` when pinning is disabled, filtered, or nothing eligible is focused.
    pub(in crate::app) fn focused_agent_pin_state(&self) -> Option<bool> {
        let (endpoint_id, pane_id) = self.focused_agent_endpoint_and_pane()?;
        self.is_pane_pin_target_pinned(&endpoint_id, &pane_id)
    }

    /// Toggle pinning for `pane_id`'s normalized target on `endpoint_id` and
    /// persist preferences. No-op when disabled, filtered, or non-agent.
    pub(super) fn toggle_agent_pin(&mut self, endpoint_id: &ClientEndpointId, pane_id: &str) {
        let Some(target) = self.effective_pin_target_for(endpoint_id, pane_id) else {
            return;
        };
        let pinned = self.pinned_agents_mut(endpoint_id);
        if !pinned.remove(&target) {
            pinned.insert(target);
        }
        self.persist_chrome_preferences();
    }

    /// Toggle pinning for the focused agent (or open worker popup).
    pub(in crate::app) fn toggle_focused_agent_pin(&mut self) {
        let Some((endpoint_id, pane_id)) = self.focused_agent_endpoint_and_pane() else {
            return;
        };
        self.toggle_agent_pin(&endpoint_id, &pane_id);
    }

    /// Toggle expansion of the sidebar `pinned` group and persist it. No-op
    /// when `pinned_agents` is disabled or an agent view filter is active.
    pub(in crate::app) fn toggle_pinned_agent_group(&mut self) {
        if !self.shell.pinned_agents || self.projection.snapshot.agent_view_label.is_some() {
            return;
        }
        let next = !self.shell_state.agent_pinned_group_expanded.unwrap_or(true);
        self.shell_state.agent_pinned_group_expanded = Some(next);
        self.persist_chrome_preferences();
    }
}
