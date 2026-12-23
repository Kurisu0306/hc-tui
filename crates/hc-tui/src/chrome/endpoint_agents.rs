// Derived from herdr src/client/shell/endpoint_agents.rs (Apache-2.0).

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::agent_folds::AgentFolds;
use super::endpoints::aggregate_agent_rows;
use super::render::{ShellHitMap, put_text};
use super::snapshot::{ClientEndpointId, ClientShellEndpoint};
use super::status::{AgentStatus, status_color, status_icon};

pub(crate) fn render_collapsed(
    buffer: &mut Buffer,
    area: Rect,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    let rows = agent_rows(endpoints, active_endpoint_id, config, false, None);
    for (index, row) in rows.into_iter().take(area.height as usize).enumerate() {
        let rect = Rect::new(area.x, area.y + index as u16, area.width, 1);
        if row.agent.focused {
            buffer.set_style(rect, Style::default().bg(config.palette.active_row_bg));
        }
        let initial = row.machine_label.chars().next().unwrap_or('?');
        put_text(
            buffer,
            rect.x,
            rect.y,
            rect.width,
            &format!(
                "{initial}{}",
                status_icon(row.agent.status, config.status_indicators)
            ),
            Style::default()
                .fg(if row.stale {
                    config.palette.overlay0
                } else {
                    status_color(row.agent.status, &config.palette)
                })
                .add_modifier(if row.stale {
                    Modifier::DIM
                } else {
                    Modifier::empty()
                }),
        );
        hits.endpoint_agents
            .push((rect, row.endpoint_id, row.agent.pane_id));
    }
}

// Keep the pinned source renderer signature for later ports.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_expanded(
    buffer: &mut Buffer,
    area: Rect,
    agent_view_label: Option<&str>,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &super::ClientShellConfig,
    folds: AgentFolds<'_>,
    agent_scroll: &mut usize,
    reveal_focused_agent: &mut bool,
    hits: &mut ShellHitMap,
) {
    if !super::agents::render_agent_panel_header(buffer, area, agent_view_label, config, hits) {
        return;
    }
    let filter = super::agent_filter::live_filter(folds.filter, endpoints);
    let list_offset = super::agent_filter::render_chips(
        buffer,
        area,
        super::agent_filter::AGENT_PANEL_TITLE_ROWS,
        || super::agent_filter::endpoint_chips(endpoints, filter),
        filter,
        config,
        hits,
    );
    let entries = panel_entries(
        endpoints,
        active_endpoint_id,
        agent_view_label,
        config,
        folds,
    );
    let reveal = std::mem::take(reveal_focused_agent);
    let target = reveal
        .then(|| {
            entries
                .iter()
                .position(|entry| matches!(entry, PanelEntry::Agent(row) if row.agent.focused))
        })
        .flatten();
    super::agents::render_agent_list(
        buffer,
        area,
        list_offset,
        &entries,
        (agent_view_label.is_some() || filter.is_some()).then_some(" no matching agents"),
        config,
        agent_scroll,
        hits,
        target,
        PanelEntry::lines,
        PanelEntry::status,
        |buffer, rect, entry, hits| match entry {
            PanelEntry::Space {
                endpoint_id,
                header,
            } => {
                if let Some(toggle) =
                    super::agents::render_space_header(buffer, rect, header, config)
                {
                    hits.extra.endpoint_agent_space_headers.push((
                        toggle,
                        endpoint_id.clone(),
                        header.space.clone(),
                    ));
                }
            }
            PanelEntry::Agent(row) => {
                hits.extra.agent_ages_shown |=
                    super::agents::render_agent_row(buffer, rect, &row.agent, config);
                if row.stale {
                    buffer.set_style(
                        rect,
                        Style::default()
                            .fg(config.palette.overlay0)
                            .add_modifier(Modifier::DIM),
                    );
                }
                hits.endpoint_agents.push((
                    rect,
                    row.endpoint_id.clone(),
                    row.agent.pane_id.clone(),
                ));
            }
        },
    );
}

/// The agents the panel lists, in its order, on Online machines: what agent
/// navigation steps through. Each carries its index among the panel's
/// rendered entries, space headers included, for the list to scroll to.
pub(crate) fn listed_agent_targets(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    agent_view_label: Option<&str>,
    config: &super::ClientShellConfig,
    folds: AgentFolds<'_>,
) -> Vec<super::endpoints::AggregateAgentTarget> {
    panel_entries(
        endpoints,
        active_endpoint_id,
        agent_view_label,
        config,
        folds,
    )
    .into_iter()
    .enumerate()
    .filter_map(|(row_index, entry)| match entry {
        PanelEntry::Agent(row) if !row.stale => Some(super::endpoints::AggregateAgentTarget {
            endpoint_id: row.endpoint_id,
            pane_id: row.agent.pane_id,
            row_index,
        }),
        _ => None,
    })
    .collect()
}

/// The position `agent_scroll` takes to show one machine's agent: its
/// index among the panel's rendered entries, space headers included.
/// `None` when the panel does not render that agent.
#[cfg(test)]
pub(crate) fn agent_entry_index(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    agent_view_label: Option<&str>,
    config: &super::ClientShellConfig,
    folds: AgentFolds<'_>,
    endpoint_id: &ClientEndpointId,
    pane_id: &str,
) -> Option<usize> {
    panel_entries(
        endpoints,
        active_endpoint_id,
        agent_view_label,
        config,
        folds,
    )
    .iter()
    .position(|entry| {
        matches!(entry, PanelEntry::Agent(row)
            if &row.endpoint_id == endpoint_id && row.agent.pane_id == pane_id)
    })
}

/// One entry of the multi-machine agents panel: an agent, or (grouped by
/// space) the header of the space whose agents follow.
enum PanelEntry {
    Space {
        endpoint_id: ClientEndpointId,
        header: super::agents::SpaceHeader,
    },
    Agent(EndpointAgentRow),
}

impl PanelEntry {
    fn lines(&self) -> usize {
        match self {
            PanelEntry::Space { .. } => 1,
            PanelEntry::Agent(row) => row.agent.rows.len(),
        }
    }

    /// The agent's status, `None` for a header. What a machine out of reach last said asks for
    /// nothing now.
    fn status(&self) -> Option<AgentStatus> {
        match self {
            PanelEntry::Space { .. } => None,
            PanelEntry::Agent(row) if row.stale => Some(AgentStatus::Unknown),
            PanelEntry::Agent(row) => Some(row.agent.status),
        }
    }
}

/// The panel's entries across machines. Sorted by space, with
/// `agent_panel_space_headers` on, no agent view and no chip filter, a
/// header opens each run of one machine's agents whose spaces share a name.
/// Spaces on different machines can share a name, so the header names the
/// machine too, and each machine folds its own. Agents of fewer than two
/// such groups get no header. A folded space keeps only its header.
fn panel_entries(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    agent_view_label: Option<&str>,
    config: &super::ClientShellConfig,
    folds: AgentFolds<'_>,
) -> Vec<PanelEntry> {
    let filtered = super::agent_filter::live_filter(folds.filter, endpoints).is_some();
    let nest = super::agent_folds::agent_panel_nests_workers(config, agent_view_label);
    let mut rows = agent_rows(endpoints, active_endpoint_id, config, nest, folds.filter);
    let starts = if !filtered && super::agent_folds::agent_panel_grouped(config, agent_view_label) {
        super::agent_groups::group_starts(
            rows.iter()
                .map(|row| (&row.endpoint_id, row.space_name.as_str())),
        )
    } else {
        Vec::new()
    };
    if filtered || !starts.is_empty() {
        rows.iter_mut()
            .for_each(|row| row.agent.drop_space_only_rows());
    }
    if starts.is_empty() {
        return rows.into_iter().map(PanelEntry::Agent).collect();
    }
    let mut entries = Vec::with_capacity(rows.len() + 2);
    let mut collapsed = false;
    for (index, row) in rows.into_iter().enumerate() {
        if starts[index] {
            collapsed = folds.is_folded(&row.endpoint_id, &row.space_name);
            entries.push(PanelEntry::Space {
                endpoint_id: row.endpoint_id.clone(),
                header: super::agents::SpaceHeader {
                    label: format!("{} · {}", row.machine_label, row.space_name),
                    space: row.space_name.clone(),
                    collapsed,
                    agents: 1 + starts[index + 1..]
                        .iter()
                        .take_while(|start| !**start)
                        .count(),
                },
            });
        }
        if !collapsed {
            entries.push(PanelEntry::Agent(row));
        }
    }
    entries
}

struct EndpointAgentRow {
    endpoint_id: ClientEndpointId,
    machine_label: String,
    stale: bool,
    /// The name the agent's space is listed under on its machine.
    space_name: String,
    agent: super::agents::AgentRow,
}

/// Every agent row across machines in panel order. With `nest`, a worker's
/// row is nested under its parent's, per machine and space.
fn agent_rows(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &super::ClientShellConfig,
    nest: bool,
    filter: Option<&super::agent_filter::AgentPanelFilter>,
) -> Vec<EndpointAgentRow> {
    let aggregated = aggregate_agent_rows(
        endpoints,
        active_endpoint_id,
        config.agent_panel_sort,
        filter,
    );
    let now_ms = super::agent_age::unix_ms_now();
    // Each machine's space names, read once.
    let mut labels = Vec::<(&ClientEndpointId, super::agent_filter::SpaceLabels<'_>)>::new();
    let levels = if nest {
        let keyed = aggregated
            .iter()
            .map(|row| {
                (
                    (&row.endpoint.endpoint_id, row.agent.workspace_id.as_str()),
                    row.agent.pane_id.as_str(),
                    row.agent.parent.as_deref(),
                )
            })
            .collect::<Vec<_>>();
        super::agent_nesting::levels_by_group(&keyed)
    } else {
        vec![Vec::new(); aggregated.len()]
    };
    aggregated
        .into_iter()
        .zip(levels)
        .filter_map(|(row, levels)| {
            let mut agent = super::agent_rows::agent_row_at(
                row.endpoint.snapshot,
                &row.agent.pane_id,
                config,
                Some(row.endpoint.label),
                now_ms,
            )?;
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
            let space_name =
                super::agent_filter::space_name(&labels[known].1, &row.agent.workspace_id)
                    .to_owned();
            agent.levels = levels;
            agent.focused &= row.endpoint.endpoint_id == active_endpoint_id;
            Some(EndpointAgentRow {
                endpoint_id: row.endpoint.endpoint_id.clone(),
                machine_label: row.endpoint.label.to_owned(),
                stale: row.endpoint.stale(),
                space_name,
                agent,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "endpoint_agents_tests.rs"]
mod tests;
