//! Multi-machine agent panel entry construction and fold projection.
use super::*;

/// The panel's entries across machines. Sorted by space, with
/// `agent_panel_space_headers` on, no agent view and no chip filter, a
/// header opens each run of one machine's agents whose spaces share a name.
/// Spaces on different machines can share a name, so the header names the
/// machine too, and each machine folds its own. Agents of fewer than two
/// such groups get no header. A folded space keeps only its header.
pub(in crate::chrome) fn panel_entries(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    agent_view_label: Option<&str>,
    config: &super::super::ClientShellConfig,
    folds: AgentFolds<'_>,
) -> Vec<PanelEntry> {
    let rows = flat_agent_rows(endpoints, active_endpoint_id, config, folds.filter);
    let folded = {
        let inputs = rows
            .iter()
            .map(|row| super::super::agent_helper_folds::FoldInput {
                endpoint_id: row.endpoint_id.clone(),
                workspace_id: row.workspace_id.as_str(),
                space_label: Some(row.space_name.as_str()),
                pane_id: row.agent.pane_id.as_str(),
                parent: row.parent.as_deref(),
                status: row.agent.status,
                focused: row.agent.focused,
            })
            .collect::<Vec<_>>();
        super::super::agent_helper_folds::fold_panel_entries(
            &inputs,
            agent_view_label,
            config,
            &folds,
        )
    };
    let stale_eps = rows
        .iter()
        .filter(|row| row.stale)
        .map(|row| row.endpoint_id.clone())
        .collect::<std::collections::HashSet<_>>();
    // Whether something above the row already names its space.
    let filtered = super::super::agent_filter::live_filter(folds.filter, endpoints).is_some();
    let mut space_named = filtered;
    let mut slots = rows.into_iter().map(Some).collect::<Vec<_>>();
    folded
        .into_iter()
        .filter_map(|entry| match entry {
            super::super::agent_helper_folds::FoldedEntry::Space {
                endpoint_id,
                workspace_id,
                label,
                collapsed,
                count,
                contains_focused,
            } => {
                space_named = true;
                let machine = endpoints
                    .iter()
                    .find(|endpoint| endpoint.endpoint_id == endpoint_id)
                    .map_or("", |endpoint| endpoint.label.as_str());
                Some(PanelEntry::Space {
                    endpoint_id,
                    header: SpaceHeader {
                        label: format!("{machine} · {label}"),
                        space: label,
                        workspace_id,
                        collapsed,
                        agents: count,
                        contains_focused,
                    },
                })
            }
            super::super::agent_helper_folds::FoldedEntry::Agent {
                input_index,
                levels,
                parent_toggle,
                hides_focused,
            } => {
                let mut row = slots[input_index].take()?;
                row.agent.levels = levels;
                row.agent.parent_toggle = parent_toggle;
                row.agent.hides_focused = hides_focused;
                if space_named {
                    row.agent.drop_space_only_rows();
                }
                Some(PanelEntry::Agent(row))
            }
            super::super::agent_helper_folds::FoldedEntry::HelperSummary {
                endpoint_id,
                parent_pane_id,
                hidden_count,
                levels,
            } => Some(PanelEntry::HelperSummary {
                stale: stale_eps.contains(&endpoint_id),
                endpoint_id,
                parent_pane_id,
                hidden_count,
                levels,
            }),
            super::super::agent_helper_folds::FoldedEntry::PinnedHeader {
                count,
                expanded,
                contains_focused,
            } => Some(PanelEntry::PinnedHeader {
                count,
                expanded,
                contains_focused,
            }),
            super::super::agent_helper_folds::FoldedEntry::IdleHeader {
                count,
                expanded,
                contains_focused,
            } => {
                space_named = filtered;
                Some(PanelEntry::IdleHeader {
                    count,
                    expanded,
                    contains_focused,
                })
            }
        })
        .collect()
}

pub(in crate::chrome) struct EndpointAgentRow {
    pub(in crate::chrome) endpoint_id: ClientEndpointId,
    pub(in crate::chrome) machine_label: String,
    pub(in crate::chrome) stale: bool,
    pub(in crate::chrome) workspace_id: String,
    pub(in crate::chrome) parent: Option<String>,
    /// The name the agent's space is listed under on its machine.
    pub(in crate::chrome) space_name: String,
    pub(in crate::chrome) agent: super::super::agents::AgentRow,
}

/// Every agent row across machines in panel order, narrowed to `filter`'s
/// space, without nesting levels.
pub(super) fn flat_agent_rows(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &super::super::ClientShellConfig,
    filter: Option<&super::super::agent_filter::AgentPanelFilter>,
) -> Vec<EndpointAgentRow> {
    let now_ms = super::super::agent_age::unix_ms_now();
    // Each machine's space names, read once.
    let labels = endpoints
        .iter()
        .filter_map(|endpoint| {
            let spaces = super::super::agent_filter::space_labels(endpoint.snapshot.as_deref()?);
            Some((&endpoint.endpoint_id, spaces))
        })
        .collect::<std::collections::HashMap<_, _>>();
    super::super::endpoints::filtered_agent_rows(
        endpoints,
        active_endpoint_id,
        config.agent_panel_sort,
        filter,
    )
    .into_iter()
    .filter_map(|row| {
        let mut agent = super::super::agent_rows::agent_row_at(
            row.endpoint.snapshot,
            &row.agent.pane_id,
            config,
            Some(row.endpoint.label),
            now_ms,
        )?;
        agent.focused &= row.endpoint.endpoint_id == active_endpoint_id;
        let spaces = labels.get(row.endpoint.endpoint_id)?;
        Some(EndpointAgentRow {
            endpoint_id: row.endpoint.endpoint_id.clone(),
            machine_label: row.endpoint.label.to_owned(),
            stale: row.endpoint.stale(),
            workspace_id: row.agent.workspace_id.clone(),
            parent: row.agent.parent.clone(),
            space_name: super::super::agent_filter::space_name(spaces, &row.agent.workspace_id)
                .to_owned(),
            agent,
        })
    })
    .collect()
}
