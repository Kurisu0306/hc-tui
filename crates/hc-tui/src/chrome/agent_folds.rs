//! Fold state for the agents panel: collapsed space groups, explicitly
//! expanded nested-helper parent rows, and the collapsible `idle` group;
//! and the space chip filter, which keeps one space's agents.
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

#[cfg(test)]
static EMPTY_STRINGS: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);
#[cfg(test)]
static EMPTY_REMOTE_STRINGS: LazyLock<HashMap<ClientEndpointId, HashSet<String>>> =
    LazyLock::new(HashMap::new);

/// Fold and expansion overrides for the agents panel on the local endpoint and
/// remote machines, and the space the panel is narrowed to.
#[derive(Clone, Copy)]
pub(crate) struct AgentFolds<'a> {
    /// Names of the folded spaces.
    pub local: &'a HashSet<String>,
    pub remote: &'a HashMap<ClientEndpointId, HashSet<String>>,
    pub expanded_helpers_local: &'a HashSet<String>,
    pub expanded_helpers_remote: &'a HashMap<ClientEndpointId, HashSet<String>>,
    pub idle_expanded: bool,
    pub pinned_local: &'a HashSet<String>,
    pub pinned_remote: &'a HashMap<ClientEndpointId, HashSet<String>>,
    pub pinned_expanded: bool,
    /// Chosen by clicking a chip; never saved.
    pub filter: Option<&'a AgentPanelFilter>,
}

impl<'a> AgentFolds<'a> {
    #[cfg(test)]
    pub(crate) fn empty() -> AgentFolds<'static> {
        AgentFolds {
            local: &EMPTY_STRINGS,
            remote: &EMPTY_REMOTE_STRINGS,
            expanded_helpers_local: &EMPTY_STRINGS,
            expanded_helpers_remote: &EMPTY_REMOTE_STRINGS,
            idle_expanded: false,
            pinned_local: &EMPTY_STRINGS,
            pinned_remote: &EMPTY_REMOTE_STRINGS,
            pinned_expanded: true,
            filter: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn from_local(local: &'a HashSet<String>) -> Self {
        Self {
            local,
            ..Self::empty()
        }
    }

    /// The names of the spaces folded on `endpoint`.
    pub(crate) fn of(&self, endpoint: &ClientEndpointId) -> Option<&'a HashSet<String>> {
        if endpoint.is_local() {
            Some(self.local)
        } else {
            self.remote.get(endpoint)
        }
    }

    /// Whether the space named `space` on `endpoint` is folded.
    pub(crate) fn is_folded(&self, endpoint: &ClientEndpointId, space: &str) -> bool {
        has_entry(self.local, self.remote, endpoint, space)
    }

    /// Whether nested helpers under `parent_pane_id` on `endpoint` are explicitly expanded.
    pub(crate) fn is_helper_expanded(
        &self,
        endpoint: &ClientEndpointId,
        parent_pane_id: &str,
    ) -> bool {
        has_entry(
            self.expanded_helpers_local,
            self.expanded_helpers_remote,
            endpoint,
            parent_pane_id,
        )
    }

    /// Whether `pane_id` on `endpoint` is pinned.
    pub(crate) fn is_pinned(&self, endpoint: &ClientEndpointId, pane_id: &str) -> bool {
        has_entry(self.pinned_local, self.pinned_remote, endpoint, pane_id)
    }
}

fn has_entry(
    local: &HashSet<String>,
    remote: &HashMap<ClientEndpointId, HashSet<String>>,
    endpoint: &ClientEndpointId,
    key: &str,
) -> bool {
    if endpoint.is_local() {
        local.contains(key)
    } else {
        remote.get(endpoint).is_some_and(|set| set.contains(key))
    }
}

/// Whether the agents panel heads its spaces: the option is on and the
/// panel is sorted by space. Only then do folds mean anything.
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
