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
use super::status::{status_color, status_icon};

pub(crate) fn render_collapsed(
    buffer: &mut Buffer,
    area: Rect,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    let rows = flat_agent_rows(endpoints, active_endpoint_id, config);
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
    active_worker_popup: Option<&str>,
    hits: &mut ShellHitMap,
) {
    render_expanded_with_compact(
        buffer,
        area,
        agent_view_label,
        endpoints,
        active_endpoint_id,
        config,
        folds,
        agent_scroll,
        reveal_focused_agent,
        active_worker_popup,
        None,
        hits,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_expanded_with_compact(
    buffer: &mut Buffer,
    area: Rect,
    agent_view_label: Option<&str>,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &super::ClientShellConfig,
    folds: AgentFolds<'_>,
    agent_scroll: &mut usize,
    reveal_focused_agent: &mut bool,
    active_worker_popup: Option<&str>,
    compact: Option<super::sidebar_compact::CompactRenderContext<'_>>,
    hits: &mut ShellHitMap,
) {
    let header_ok = if compact.is_some() {
        let counts = super::sidebar_compact::compact_endpoint_agent_counts(endpoints);
        super::sidebar_compact_chrome::render_compact_agent_panel_header(
            buffer,
            area,
            agent_view_label,
            counts,
            config,
            hits,
        )
    } else {
        super::agents::render_agent_panel_header(buffer, area, agent_view_label, config, hits)
    };
    if !header_ok {
        return;
    }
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
            active_worker_popup
                .and_then(|worker| {
                    entries.iter().position(|entry| {
                        matches!(entry, PanelEntry::Agent(row) if row.agent.pane_id == worker)
                    })
                })
                .or_else(|| {
                    entries
                        .iter()
                        .position(
                            |entry| matches!(entry, PanelEntry::Agent(row) if row.agent.focused),
                        )
                        .or_else(|| entries.iter().position(PanelEntry::encloses_focused))
                })
        })
        .flatten();
    let grouped = super::agent_folds::agent_panel_grouped(config, agent_view_label);
    let (header_rows, row_gap) = if compact.is_some() {
        (2, 0)
    } else {
        (3, config.agents.row_gap)
    };
    super::agents::render_agent_list_with_layout(
        buffer,
        area,
        header_rows,
        row_gap,
        &entries,
        agent_view_label.map(|_| " no matching agents"),
        config,
        agent_scroll,
        hits,
        target,
        PanelEntry::lines,
        PanelEntry::is_open_header,
        |buffer, rect, entry, hits| match entry {
            PanelEntry::Space {
                label,
                endpoint_id,
                workspace_id,
                gap,
                collapsed,
                ..
            } => {
                if let Some(line) = super::agents::render_space_header(
                    buffer,
                    rect,
                    (label, *collapsed),
                    *gap,
                    config,
                ) {
                    hits.extra.endpoint_agent_space_headers.push((
                        line,
                        endpoint_id.clone(),
                        workspace_id.clone(),
                    ));
                }
            }
            PanelEntry::Agent(row) => {
                if let Some(ctx) = compact {
                    let machine = (!grouped).then_some(row.machine_label.as_str());
                    super::sidebar_compact_expanded::render_compact_endpoint_agent_entry(
                        buffer,
                        rect,
                        &row.endpoint_id,
                        &row.agent,
                        machine,
                        row.stale,
                        endpoints,
                        config,
                        ctx,
                        hits,
                    );
                } else {
                    super::agents::render_agent_row(buffer, rect, &row.agent, config);
                    if config.mouse_capture
                        && row.agent.parent_toggle.is_some()
                        && let Some(toggle) = super::agent_rows::helper_toggle_rect(rect)
                    {
                        hits.extra.agent_helper_toggles.push((
                            toggle,
                            row.endpoint_id.clone(),
                            row.agent.pane_id.clone(),
                        ));
                    }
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
            }
            PanelEntry::HelperSummary {
                endpoint_id,
                parent_pane_id,
                hidden_count,
                levels,
                stale,
            } => {
                super::agent_rows::render_helper_summary(
                    buffer,
                    rect,
                    *hidden_count,
                    levels,
                    config,
                );
                if *stale {
                    buffer.set_style(
                        rect,
                        Style::default()
                            .fg(config.palette.overlay0)
                            .add_modifier(Modifier::DIM),
                    );
                }
                if config.mouse_capture {
                    hits.extra.agent_helper_summaries.push((
                        rect,
                        endpoint_id.clone(),
                        parent_pane_id.clone(),
                    ));
                }
            }
            PanelEntry::PinnedHeader {
                count,
                expanded,
                gap,
                ..
            } => {
                if let Some(line) = super::agents::render_space_header(
                    buffer,
                    rect,
                    (&format!("pinned {count}"), !*expanded),
                    *gap,
                    config,
                ) && config.mouse_capture
                {
                    hits.extra.agent_pinned_header = Some(line);
                }
            }
            PanelEntry::IdleHeader {
                count,
                expanded,
                gap,
                ..
            } => {
                if let Some(line) = super::agents::render_space_header(
                    buffer,
                    rect,
                    (&format!("idle {count}"), !*expanded),
                    *gap,
                    config,
                ) && config.mouse_capture
                {
                    hits.extra.agent_idle_header = Some(line);
                }
            }
        },
    );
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
/// space) the name of the space whose agents follow.
pub(super) enum PanelEntry {
    /// A space header; `gap` puts a blank line above every group but the first.
    Space {
        label: String,
        endpoint_id: ClientEndpointId,
        workspace_id: String,
        gap: bool,
        /// The space's agents are folded away.
        collapsed: bool,
        contains_focused: bool,
    },
    Agent(EndpointAgentRow),
    HelperSummary {
        endpoint_id: ClientEndpointId,
        parent_pane_id: String,
        hidden_count: usize,
        levels: Vec<bool>,
        stale: bool,
    },
    PinnedHeader {
        count: usize,
        expanded: bool,
        gap: bool,
        contains_focused: bool,
    },
    IdleHeader {
        count: usize,
        expanded: bool,
        gap: bool,
        contains_focused: bool,
    },
}

impl PanelEntry {
    fn lines(&self) -> usize {
        match self {
            PanelEntry::Space { gap, .. }
            | PanelEntry::PinnedHeader { gap, .. }
            | PanelEntry::IdleHeader { gap, .. } => 1 + usize::from(*gap),
            PanelEntry::Agent(row) => {
                if row.agent.compact {
                    1
                } else {
                    row.agent.rows.len()
                }
            }
            PanelEntry::HelperSummary { .. } => 1,
        }
    }

    pub(super) fn encloses_focused(&self) -> bool {
        match self {
            PanelEntry::Space {
                contains_focused, ..
            }
            | PanelEntry::PinnedHeader {
                contains_focused, ..
            }
            | PanelEntry::IdleHeader {
                contains_focused, ..
            } => *contains_focused,
            PanelEntry::Agent(row) => row.agent.hides_focused,
            PanelEntry::HelperSummary { .. } => false,
        }
    }

    fn is_open_header(&self) -> bool {
        matches!(
            self,
            PanelEntry::Space {
                collapsed: false,
                ..
            } | PanelEntry::PinnedHeader { expanded: true, .. }
                | PanelEntry::IdleHeader { expanded: true, .. }
        )
    }
}

/// The panel's entries across machines. With `agent_panel_space_headers`
/// on, sorted by space and not filtered to a view, a header with the
/// space's name opens each run of one machine's space, as the Herdr app
/// heads its grouped list: the machine is not named, and a space of the
/// same name on another machine opens a group of its own. A space in
/// `folds` keeps only its header.
#[path = "endpoint_agent_entries.rs"]
mod entries;
use entries::flat_agent_rows;
pub(super) use entries::{EndpointAgentRow, panel_entries};

#[cfg(test)]
#[path = "endpoint_agents_tests.rs"]
mod tests;
