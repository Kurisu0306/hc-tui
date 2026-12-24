//! Folding space groups and narrowing the agents list to one space: the
//! control on a space header toggles its space, folds are remembered per
//! machine, a chip narrows the list for this run, and folded or filtered
//! out agents are left out of agent navigation.
use super::*;
use crate::chrome::agent_filter::AgentPanelFilter;
use crate::chrome::agent_folds::AgentFolds;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellSnapshot};
use std::collections::HashSet;

impl App {
    /// The folds and filter the agents lists render and count rows with.
    pub(super) fn agent_folds(&self) -> AgentFolds<'_> {
        AgentFolds {
            local: &self.shell_state.collapsed_agent_spaces,
            remote: &self.shell_state.remote_collapsed_agent_spaces,
            filter: self.agent_filter(),
            expanded_helpers_local: &self.shell_state.expanded_agent_helpers,
            expanded_helpers_remote: &self.shell_state.remote_expanded_agent_helpers,
            idle_expanded: self.shell_state.agent_idle_group_expanded.unwrap_or(false),
            pinned_local: &self.shell_state.pinned_agents,
            pinned_remote: &self.shell_state.remote_pinned_agents,
            pinned_expanded: self.shell_state.agent_pinned_group_expanded.unwrap_or(true),
        }
    }

    /// The space the lists are narrowed to. The compact sidebar has no chips
    /// to see or undo it with, so it lists every space.
    pub(super) fn agent_filter(&self) -> Option<&AgentPanelFilter> {
        self.shell_state
            .agent_panel_filter
            .as_ref()
            .filter(|_| !self.shell.compact_sidebar)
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

    /// A click on a header's fold control: fold or unfold the space named
    /// `space` on `endpoint_id`, and remember it.
    pub(in crate::app) fn toggle_collapsed_agent_space(
        &mut self,
        endpoint_id: &ClientEndpointId,
        space: String,
    ) {
        let folds = self.agent_folds_mut(endpoint_id);
        if !folds.remove(&space) {
            folds.insert(space);
        }
        self.persist_chrome_preferences();
    }

    /// A click on a space chip: narrow the agents list to `target`. The
    /// selected space's chip, or `all` (`None`), returns to every space.
    pub(in crate::app) fn choose_agent_filter(&mut self, target: Option<AgentPanelFilter>) {
        let filter =
            target.filter(|target| self.shell_state.agent_panel_filter.as_ref() != Some(target));
        if filter != self.shell_state.agent_panel_filter {
            self.shell_state.agent_panel_filter = filter;
            self.shell_state.agent_scroll = 0;
        }
    }

    /// Returns the agents lists to every space, unfolded: the mobile
    /// switcher has no chips or headers to click.
    pub(in crate::app) fn show_all_agent_spaces(&mut self) {
        self.shell_state.agent_panel_filter = None;
        let folded = !self.shell_state.collapsed_agent_spaces.is_empty()
            || self
                .shell_state
                .remote_collapsed_agent_spaces
                .values()
                .any(|spaces| !spaces.is_empty());
        if folded {
            self.shell_state.collapsed_agent_spaces.clear();
            self.shell_state.remote_collapsed_agent_spaces.clear();
            self.persist_chrome_preferences();
        }
    }

    /// The name the space of agent `pane_id` on `endpoint_id` is listed
    /// under.
    fn agent_space(&self, endpoint_id: &ClientEndpointId, pane_id: &str) -> Option<String> {
        let snapshot = self.endpoint_snapshot(endpoint_id)?;
        let agent = snapshot
            .agents
            .iter()
            .find(|agent| agent.pane_id == pane_id)?;
        let spaces = crate::chrome::agent_filter::space_labels(snapshot);
        Some(crate::chrome::agent_filter::space_name(&spaces, &agent.workspace_id).to_owned())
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
            && let Some(space) = self.agent_space(endpoint_id, pane_id)
        {
            changed |= self.agent_folds_mut(endpoint_id).remove(&space);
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

    /// Scroll the single-machine agents list to `pane_id`'s row, counted in
    /// the entries as rendered now (space headers included, folded agents
    /// not); `fallback` stands in when the panel does not render it.
    pub(super) fn scroll_to_agent_row(&mut self, pane_id: &str, fallback: usize) {
        if self.shell.sidebar_tree {
            // The tree's entries are its own: its list finds the focused
            // agent's on its next frame.
            self.shell_state.reveal_focused_agent = true;
            return;
        }
        let folds = self.agent_folds();
        let row = crate::chrome::agent_rows::panel_rows_with_folds(
            &self.projection.snapshot,
            &self.shell,
            &folds,
        )
        .iter()
        .position(|row| matches!(row, crate::chrome::agents::PanelRow::Agent(agent) if agent.pane_id == pane_id))
        .unwrap_or(fallback);
        self.shell_state.agent_scroll = row.min(self.hit_map.agent_max_scroll);
    }

    /// The single machine's agents in the order agent navigation steps
    /// through: what its list shows, without folded or filtered-out agents.
    pub(super) fn local_agent_targets(&self) -> Vec<String> {
        let snapshot = &self.projection.snapshot;
        let endpoint_id = &self.projection.active_endpoint_id;
        crate::chrome::agents::ordered_agent_pane_ids_in(
            snapshot,
            self.shell
                .agent_list_order(self.agent_folds(), endpoint_id, snapshot),
        )
    }
}
