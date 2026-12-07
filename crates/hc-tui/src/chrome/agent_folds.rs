//! What narrows the agents lists on this client: folded space groups and
//! the space chip filter. A folded space keeps its header and loses its
//! agent rows; a filter keeps one space's agents.
//!
//! Spaces are told apart by the name the spaces list shows, as the Herdr
//! fork does: spaces opened on the same folder share a name and read as one
//! project, so they fold and filter together.
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::LazyLock;

use super::agent_filter::AgentPanelFilter;
use super::agents::AgentListOrder;
use super::snapshot::{ClientEndpointId, ClientShellSnapshot};

/// The space names folded on the local endpoint and on each remote one,
/// and the space the agents panel is narrowed to.
#[derive(Clone, Copy)]
pub(crate) struct AgentFolds<'a> {
    pub local: &'a HashSet<String>,
    pub remote: &'a HashMap<ClientEndpointId, HashSet<String>>,
    /// Chosen by clicking a chip; never saved.
    pub filter: Option<&'a AgentPanelFilter>,
}

#[cfg(test)]
impl AgentFolds<'static> {
    /// Nothing folded and no filter.
    pub(crate) fn none() -> Self {
        static NO_LOCAL: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);
        static NO_REMOTE: LazyLock<HashMap<ClientEndpointId, HashSet<String>>> =
            LazyLock::new(HashMap::new);
        Self {
            local: &NO_LOCAL,
            remote: &NO_REMOTE,
            filter: None,
        }
    }
}

impl<'a> AgentFolds<'a> {
    /// The space names folded on `endpoint`.
    pub(crate) fn of(&self, endpoint: &ClientEndpointId) -> Option<&'a HashSet<String>> {
        if endpoint.is_local() {
            Some(self.local)
        } else {
            self.remote.get(endpoint)
        }
    }

    /// Whether the space named `space` on `endpoint` is folded.
    pub(crate) fn is_folded(&self, endpoint: &ClientEndpointId, space: &str) -> bool {
        self.of(endpoint)
            .is_some_and(|folded| folded.contains(space))
    }
}

/// Whether the agents panel heads its spaces: the option is on and the
/// panel is sorted by space. Only then do folds mean anything there.
pub(crate) fn space_headers_shown(config: &super::ClientShellConfig) -> bool {
    config.agent_panel_space_headers
        && config.agent_panel_sort == crate::config::AgentPanelSortConfig::Spaces
}

/// Whether the panel may draw space headers right now: headers shown and no
/// agent view filtering the list. The list still needs two spaces for them.
pub(crate) fn agent_panel_grouped(
    config: &super::ClientShellConfig,
    agent_view_label: Option<&str>,
) -> bool {
    space_headers_shown(config) && agent_view_label.is_none()
}

/// Whether the panel nests a worker's row under its parent's right now:
/// worker nesting is on, the panel is sorted by space and no agent view
/// filters it. Space headers (and so folds) do not decide it: a worker
/// nests with or without them.
pub(crate) fn agent_panel_nests_workers(
    config: &super::ClientShellConfig,
    agent_view_label: Option<&str>,
) -> bool {
    config.nest_worker_terminals
        && config.agent_panel_sort == crate::config::AgentPanelSortConfig::Spaces
        && agent_view_label.is_none()
}

impl super::ClientShellConfig {
    /// The order one machine's agents are listed and stepped through in:
    /// the panel's sort narrowed by the chip filter, without the agents of
    /// folded spaces, and arranged as the tree sidebar when that is on.
    pub(crate) fn agent_list_order<'a>(
        &'a self,
        folds: AgentFolds<'a>,
        endpoint_id: &ClientEndpointId,
        snapshot: &ClientShellSnapshot,
    ) -> AgentListOrder<'a> {
        AgentListOrder {
            sort: self.agent_panel_sort,
            space: super::agent_filter::filter_space(folds.filter, endpoint_id, snapshot),
            collapsed: folds
                .of(endpoint_id)
                .filter(|_| self.sidebar_tree || space_headers_shown(self)),
            tree: self.sidebar_tree,
        }
    }
}
