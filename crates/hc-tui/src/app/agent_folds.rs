//! Folding space groups and narrowing the agents list to one space: the
//! control on a space header toggles its space, folds are remembered per
//! machine, a chip narrows the list for this run, and folded or filtered
//! out agents are left out of agent navigation.
use super::*;
use crate::chrome::agent_filter::AgentPanelFilter;
use crate::chrome::agent_folds::AgentFolds;
use crate::chrome::snapshot::ClientEndpointId;
use std::collections::HashSet;

impl App {
    /// The folds and filter the agents lists render and count rows with.
    pub(super) fn agent_folds(&self) -> AgentFolds<'_> {
        AgentFolds {
            local: &self.shell_state.collapsed_agent_spaces,
            remote: &self.shell_state.remote_collapsed_agent_spaces,
            filter: self.shell_state.agent_panel_filter.as_ref(),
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
        let row = crate::chrome::agents::panel_rows(
            &self.projection.snapshot,
            &self.shell,
            &self.projection.active_endpoint_id,
            self.agent_folds(),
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
