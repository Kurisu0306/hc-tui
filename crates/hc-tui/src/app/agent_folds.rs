//! Folding space groups in the agents panel: a header click toggles its
//! space, folds are remembered per machine, and agent navigation onto an
//! agent in a folded space unfolds it first.
use super::*;
use crate::chrome::agent_folds::AgentFolds;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellSnapshot};
use std::collections::HashSet;

impl App {
    /// The fold state the panel renders and counts rows with.
    pub(super) fn agent_folds(&self) -> AgentFolds<'_> {
        AgentFolds {
            local: &self.shell_state.collapsed_agent_spaces,
            remote: &self.shell_state.remote_collapsed_agent_spaces,
            expanded_helpers_local: &self.shell_state.expanded_agent_helpers,
            expanded_helpers_remote: &self.shell_state.remote_expanded_agent_helpers,
            idle_expanded: self.shell_state.agent_idle_group_expanded.unwrap_or(false),
            pinned_local: &self.shell_state.pinned_agents,
            pinned_remote: &self.shell_state.remote_pinned_agents,
            pinned_expanded: self.shell_state.agent_pinned_group_expanded.unwrap_or(true),
        }
    }

    fn agent_folds_mut(&mut self, endpoint_id: &ClientEndpointId) -> &mut HashSet<String> {
        if endpoint_id.is_local() {
            &mut self.shell_state.collapsed_agent_spaces
        } else {
            self.shell_state
                .remote_collapsed_agent_spaces
                .entry(endpoint_id.clone())
                .or_default()
        }
    }

    /// A header click: fold or unfold `workspace_id` of `endpoint_id`, and
    /// remember it.
    pub(in crate::app) fn toggle_collapsed_agent_space(
        &mut self,
        endpoint_id: &ClientEndpointId,
        workspace_id: String,
    ) {
        let folds = self.agent_folds_mut(endpoint_id);
        if !folds.remove(&workspace_id) {
            folds.insert(workspace_id);
        }
        self.persist_chrome_preferences();
    }

    /// The workspace of agent `pane_id` on `endpoint_id`.
    fn agent_workspace(&self, endpoint_id: &ClientEndpointId, pane_id: &str) -> Option<String> {
        let find = |snapshot: &ClientShellSnapshot| {
            snapshot
                .agents
                .iter()
                .find(|agent| agent.pane_id == pane_id)
                .map(|agent| agent.workspace_id.clone())
        };
        self.projection
            .endpoints
            .iter()
            .find(|endpoint| &endpoint.endpoint_id == endpoint_id)
            .and_then(|endpoint| endpoint.snapshot.as_deref())
            .and_then(find)
    }

    fn expanded_helpers_mut(&mut self, endpoint_id: &ClientEndpointId) -> &mut HashSet<String> {
        if endpoint_id.is_local() {
            &mut self.shell_state.expanded_agent_helpers
        } else {
            self.shell_state
                .remote_expanded_agent_helpers
                .entry(endpoint_id.clone())
                .or_default()
        }
    }

    pub(super) fn endpoint_snapshot(
        &self,
        endpoint_id: &ClientEndpointId,
    ) -> Option<&ClientShellSnapshot> {
        self.projection
            .endpoints
            .iter()
            .find(|endpoint| &endpoint.endpoint_id == endpoint_id)
            .and_then(|endpoint| endpoint.snapshot.as_deref())
            .or_else(|| {
                (endpoint_id == &self.projection.active_endpoint_id)
                    .then_some(&self.projection.snapshot)
            })
    }

    /// A header or summary click: fold or unfold nested helpers of
    /// `parent_pane_id` on `endpoint_id`, and remember it.
    pub(in crate::app) fn toggle_expanded_agent_helpers(
        &mut self,
        endpoint_id: &ClientEndpointId,
        parent_pane_id: String,
    ) {
        let expanded = self.expanded_helpers_mut(endpoint_id);
        if !expanded.remove(&parent_pane_id) {
            expanded.insert(parent_pane_id);
        }
        self.persist_chrome_preferences();
    }

    /// Toggle expansion of the sidebar `idle` group and remember it.
    pub(in crate::app) fn toggle_idle_agent_group(&mut self) {
        if !self.shell.fold_idle_agents || self.projection.snapshot.agent_view_label.is_some() {
            return;
        }
        let next = !self.shell_state.agent_idle_group_expanded.unwrap_or(false);
        self.shell_state.agent_idle_group_expanded = Some(next);
        self.persist_chrome_preferences();
    }

    /// Toggle helper folding for the focused agent (or its outermost folded /
    /// nearest enclosing parent if focused on a nested child).
    pub(in crate::app) fn toggle_focused_agent_helpers(&mut self) {
        let Some((endpoint_id, target_pane_id)) = self.focused_agent_endpoint_and_pane() else {
            return;
        };
        let Some(snapshot) = self.endpoint_snapshot(&endpoint_id) else {
            return;
        };
        let ordered =
            crate::chrome::agents::ordered_agent_pane_ids(snapshot, self.shell.agent_panel_sort);
        let folds = self.agent_folds();
        let Some(parent_pane_id) = crate::chrome::agent_reveal::toggleable_parent_for_pane(
            snapshot,
            self.projection.snapshot.agent_view_label.as_deref(),
            &self.shell,
            &ordered,
            &endpoint_id,
            &folds,
            &target_pane_id,
        ) else {
            return;
        };
        self.toggle_expanded_agent_helpers(&endpoint_id, parent_pane_id);
    }

    /// Agent navigation onto `pane_id` reveals it: unfold the `pinned` group,
    /// `idle` group, its original space (when in the main section), and any
    /// folded helper ancestors so the focused row is never invisible.
    pub(super) fn unfold_agent_space_of(&mut self, endpoint_id: &ClientEndpointId, pane_id: &str) {
        let mut changed = false;
        let plan = self.endpoint_snapshot(endpoint_id).map(|snapshot| {
            let ordered = crate::chrome::agents::ordered_agent_pane_ids(
                snapshot,
                self.shell.agent_panel_sort,
            );
            let folds = self.agent_folds();
            crate::chrome::agent_reveal::reveal_plan_for_agent_with_folds(
                snapshot,
                self.projection.snapshot.agent_view_label.as_deref(),
                &self.shell,
                &ordered,
                endpoint_id,
                &folds,
                pane_id,
            )
        });
        let in_pinned_group = plan.as_ref().is_some_and(|plan| plan.in_pinned_group);
        let in_idle_group = plan.as_ref().is_some_and(|plan| plan.in_idle_group);
        if !in_pinned_group
            && !in_idle_group
            && crate::chrome::agent_folds::space_headers_shown(&self.shell)
            && let Some(workspace_id) = self.agent_workspace(endpoint_id, pane_id)
        {
            changed |= self.agent_folds_mut(endpoint_id).remove(&workspace_id);
        }
        if let Some(plan) = plan {
            if plan.in_pinned_group && self.shell_state.agent_pinned_group_expanded == Some(false) {
                self.shell_state.agent_pinned_group_expanded = Some(true);
                changed = true;
            }
            if plan.in_idle_group && self.shell_state.agent_idle_group_expanded != Some(true) {
                self.shell_state.agent_idle_group_expanded = Some(true);
                changed = true;
            }
            if !plan.ancestors_to_expand.is_empty() {
                let expanded = self.expanded_helpers_mut(endpoint_id);
                for ancestor in plan.ancestors_to_expand {
                    changed |= expanded.insert(ancestor);
                }
            }
        }
        if changed {
            self.persist_chrome_preferences();
        }
    }
}
