// Derived from herdr src/client/shell/endpoint_sidebar.rs,
// src/client/shell/endpoints.rs, and src/client/shell/aggregate_navigation.rs
// (Apache-2.0).

use std::collections::HashSet;

use super::agent_urgency::urgency_by_pane;
use super::palette::Palette;
use super::render::ShellRenderState;
use super::snapshot::{
    ClientEndpointId, ClientEndpointStatus, ClientShellEndpoint, ClientShellSnapshot,
    EndpointDetail,
};

pub(crate) fn endpoint_status_presentation(
    status: ClientEndpointStatus,
    palette: &Palette,
) -> (&'static str, &'static str, ratatui::style::Color) {
    match status {
        ClientEndpointStatus::Connecting => ("◐", "connecting", palette.yellow),
        ClientEndpointStatus::Online => ("●", "online", palette.green),
        ClientEndpointStatus::Reconnecting => ("◐", "reconnecting", palette.yellow),
        ClientEndpointStatus::Attention => ("!", "attention", palette.red),
        ClientEndpointStatus::Disabled => ("·", "disabled", palette.overlay0),
    }
}

/// hc-tui only: [`endpoint_status_presentation`] refined by the machine's
/// detail — glyph, state word and colour.
pub(crate) fn endpoint_badge(
    endpoint: &ClientShellEndpoint,
    palette: &Palette,
) -> (&'static str, String, ratatui::style::Color) {
    let (glyph, word, color) = endpoint_status_presentation(endpoint.status, palette);
    match &endpoint.detail {
        Some(EndpointDetail::Down(state)) => ("·", state.clone(), palette.overlay0),
        Some(EndpointDetail::NeedsLogin) => (glyph, "needs login".into(), color),
        None => (glyph, word.into(), color),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CachedEndpointSnapshot<'a> {
    pub(super) endpoint_id: &'a ClientEndpointId,
    pub(super) label: &'a str,
    pub(super) status: ClientEndpointStatus,
    pub(super) snapshot: &'a ClientShellSnapshot,
    /// The endpoint's own recency map (pane_id → observed change order).
    pub(super) agent_recency: &'a std::collections::HashMap<String, u64>,
}

impl CachedEndpointSnapshot<'_> {
    pub(super) fn stale(self) -> bool {
        self.status != ClientEndpointStatus::Online
    }
}

pub(crate) fn cached_endpoint_snapshots(
    endpoints: &[ClientShellEndpoint],
) -> impl Iterator<Item = CachedEndpointSnapshot<'_>> {
    endpoints.iter().filter_map(|endpoint| {
        endpoint
            .snapshot
            .as_deref()
            .map(|snapshot| CachedEndpointSnapshot {
                endpoint_id: &endpoint.endpoint_id,
                label: &endpoint.label,
                status: endpoint.status,
                snapshot,
                agent_recency: &endpoint.agent_recency,
            })
    })
}

pub(crate) struct AggregateAgentRow<'a> {
    pub endpoint: CachedEndpointSnapshot<'a>,
    pub agent: &'a super::snapshot::ClientShellAgent,
    pub recency: u64,
    /// The priority of the agent or of its most urgent hidden worker,
    /// whichever is higher (`agent_urgency`).
    pub urgency: u8,
}

/// Endpoint-ordered agent rows. `agent_view` filtering is not part of hc-tui's
/// M2 projection, so this is the reference's non-view path. Each machine's
/// same-named spaces are kept together in the grouped order.
pub(crate) fn aggregate_agent_rows<'a>(
    endpoints: &'a [ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    sort: crate::config::AgentPanelSortConfig,
) -> Vec<AggregateAgentRow<'a>> {
    let mut rows = cached_endpoint_snapshots(endpoints)
        .flat_map(|endpoint| {
            let urgency = urgency_by_pane(&endpoint.snapshot.agents);
            super::agents::ordered_agent_pane_ids(endpoint.snapshot, sort)
                .into_iter()
                .filter_map(move |pane_id| {
                    let agent = endpoint
                        .snapshot
                        .agents
                        .iter()
                        .find(|agent| agent.pane_id == pane_id)?;
                    Some(AggregateAgentRow {
                        recency: endpoint.agent_recency.get(&pane_id).copied().unwrap_or(0),
                        urgency: urgency.of(&pane_id),
                        endpoint,
                        agent,
                    })
                })
        })
        .collect::<Vec<_>>();
    if sort == crate::config::AgentPanelSortConfig::Priority {
        rows.sort_by_key(|row| {
            (
                row.endpoint.stale(),
                std::cmp::Reverse(row.urgency),
                std::cmp::Reverse(row.recency),
            )
        });
    }
    let _ = active_endpoint_id;
    rows
}

/// `aggregate_agent_rows` narrowed to the chip `filter`'s space while that
/// space exists.
pub(crate) fn filtered_agent_rows<'a>(
    endpoints: &'a [ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    sort: crate::config::AgentPanelSortConfig,
    filter: Option<&super::agent_filter::AgentPanelFilter>,
) -> Vec<AggregateAgentRow<'a>> {
    let mut rows = aggregate_agent_rows(endpoints, active_endpoint_id, sort);
    if let Some(filter) = super::agent_filter::live_filter(filter, endpoints) {
        let spaces = endpoints
            .iter()
            .find(|endpoint| endpoint.endpoint_id == filter.endpoint_id)
            .and_then(|endpoint| endpoint.snapshot.as_deref())
            .map(super::agent_filter::space_labels)
            .unwrap_or_default();
        rows.retain(|row| {
            row.endpoint.endpoint_id == &filter.endpoint_id
                && super::agent_filter::space_name(&spaces, &row.agent.workspace_id) == filter.space
        });
    }
    rows
}

/// The agent rows a list without space headers of its own shows, such as
/// the mobile switcher: `aggregate_agent_rows` without the agents the
/// sidebar folds away, and in the tree sidebar's order when that is on.
pub(crate) fn listed_agent_rows<'a>(
    endpoints: &'a [ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    agent_view_label: Option<&str>,
    config: &super::ClientShellConfig,
    folds: super::agent_folds::AgentFolds<'_>,
) -> Vec<AggregateAgentRow<'a>> {
    // A single machine's order is its own: folds, filter and tree included.
    if let (Some(endpoint), 1) = (cached_endpoint_snapshots(endpoints).next(), endpoints.len()) {
        let urgency = urgency_by_pane(&endpoint.snapshot.agents);
        let order = config.agent_list_order(folds, endpoint.endpoint_id, endpoint.snapshot);
        return super::agents::ordered_agent_pane_ids_in(endpoint.snapshot, order)
            .into_iter()
            .filter_map(|pane_id| {
                let agent = endpoint
                    .snapshot
                    .agents
                    .iter()
                    .find(|agent| agent.pane_id == pane_id)?;
                Some(AggregateAgentRow {
                    recency: endpoint.agent_recency.get(&pane_id).copied().unwrap_or(0),
                    urgency: urgency.of(&pane_id),
                    endpoint,
                    agent,
                })
            })
            .collect();
    }
    let mut rows = filtered_agent_rows(
        endpoints,
        active_endpoint_id,
        config.agent_panel_sort,
        folds.filter,
    );
    let filtered = super::agent_filter::live_filter(folds.filter, endpoints).is_some();
    if filtered || !super::agent_folds::agent_panel_grouped(config, agent_view_label) {
        return rows;
    }
    // Each machine's space names, read once.
    let mut labels = Vec::<(&ClientEndpointId, super::agent_filter::SpaceLabels<'_>)>::new();
    let names = rows
        .iter()
        .map(|row| {
            let known = labels
                .iter()
                .position(|(endpoint_id, _)| *endpoint_id == row.endpoint.endpoint_id)
                .unwrap_or_else(|| {
                    labels.push((
                        row.endpoint.endpoint_id,
                        super::agent_filter::space_labels(row.endpoint.snapshot),
                    ));
                    labels.len() - 1
                });
            super::agent_filter::space_name(&labels[known].1, &row.agent.workspace_id).to_owned()
        })
        .collect::<Vec<_>>();
    let groups = rows
        .iter()
        .zip(&names)
        .map(|(row, name)| (row.endpoint.endpoint_id, name.as_str()));
    // Fewer than two groups draw no header, so nothing there is folded.
    if super::agent_groups::group_starts(groups).is_empty() {
        return rows;
    }
    let mut names = names.into_iter();
    rows.retain(|row| {
        names
            .next()
            .is_none_or(|name| !folds.is_folded(row.endpoint.endpoint_id, &name))
    });
    rows
}

/// One row of `aggregate_agent_rows` usable as a navigation target:
/// its endpoint, its pane, and its position in the rendered
/// (unfiltered) list so reveal can scroll to the row the sidebar drew.
#[derive(Clone)]
pub(crate) struct AggregateAgentTarget {
    pub endpoint_id: ClientEndpointId,
    pub pane_id: String,
    /// Index in `listed_agent_rows`, stale endpoints' rows included: where
    /// the sidebar scrolls to when the panel does not render the row.
    pub row_index: usize,
}

/// The agent rows previous/next/focus agent navigation may land on:
/// `listed_agent_rows` reduced to endpoints whose transport is Online. An
/// agent in a folded space or filtered out is not a target; one inside a
/// folded parent, the `pinned` or the `idle` group is, and landing on it
/// opens that. Derived from `aggregate_navigation.rs::online_agent_targets`.
pub(crate) fn online_agent_targets(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    agent_view_label: Option<&str>,
    config: &super::ClientShellConfig,
    folds: super::agent_folds::AgentFolds<'_>,
) -> Vec<AggregateAgentTarget> {
    listed_agent_rows(
        endpoints,
        active_endpoint_id,
        agent_view_label,
        config,
        folds,
    )
    .into_iter()
    .enumerate()
    .filter(|(_, row)| row.endpoint.status == ClientEndpointStatus::Online)
    .map(|(row_index, row)| AggregateAgentTarget {
        endpoint_id: row.endpoint.endpoint_id.clone(),
        pane_id: row.agent.pane_id.clone(),
        row_index,
    })
    .collect()
}

pub(crate) fn collapsed_groups_for_endpoint<'a>(
    state: &'a ShellRenderState<'_>,
    endpoint_id: &ClientEndpointId,
) -> Option<&'a HashSet<String>> {
    if endpoint_id.is_local() {
        Some(state.collapsed_groups)
    } else {
        state.remote_collapsed_groups.get(endpoint_id)
    }
}
