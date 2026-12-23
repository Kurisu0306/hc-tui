// Derived from herdr src/client/shell/agent_sidebar.rs (Apache-2.0).

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use std::collections::HashSet;

use super::agent_folds::AgentFolds;
#[cfg(test)]
pub(crate) use super::agent_rows::agent_row;
pub(crate) use super::agent_rows::{
    AgentRow, PanelRow, SpaceHeader, panel_rows, panel_rows_among, render_agent_row,
    render_space_header,
};
use super::agent_urgency::urgency_by_pane;
use super::render::{ShellHitMap, display_width, put_text};
use super::snapshot::{
    ClientEndpointId, ClientShellAgent, ClientShellSnapshot, ClientShellWorkspace,
};
use super::status::AgentStatus;

/// How one machine's agents are listed.
#[derive(Clone, Copy)]
pub(crate) struct AgentListOrder<'a> {
    pub sort: crate::config::AgentPanelSortConfig,
    /// Space name the list is narrowed to.
    pub space: Option<&'a str>,
    /// Space names whose agents are folded away. `None` keeps every agent, as a list that
    /// draws the folded spaces' headers itself needs.
    pub collapsed: Option<&'a HashSet<String>>,
    /// Tree sidebar: spaces in spaces-list order, each one's agents by urgency.
    pub tree: bool,
}

/// The agents of `snapshot` in panel order, with nothing folded or filtered.
pub(crate) fn ordered_agent_pane_ids(
    snapshot: &ClientShellSnapshot,
    sort: crate::config::AgentPanelSortConfig,
) -> Vec<String> {
    ordered_agent_pane_ids_in(
        snapshot,
        AgentListOrder {
            sort,
            space: None,
            collapsed: None,
            tree: false,
        },
    )
}

pub(crate) fn ordered_agent_pane_ids_in(
    snapshot: &ClientShellSnapshot,
    order: AgentListOrder<'_>,
) -> Vec<String> {
    // Only orders that compare space names need them.
    let gathers = order.sort == crate::config::AgentPanelSortConfig::Spaces
        && snapshot.agent_view_label.is_none()
        && snapshot.agents.len() > 1;
    let spaces = if order.space.is_some() || order.tree || gathers {
        super::agent_filter::space_labels(snapshot)
    } else {
        Vec::new()
    };
    ordered_agent_pane_ids_among(snapshot, &spaces, order)
}

/// `ordered_agent_pane_ids_in` for a caller that already holds the snapshot's `spaces`.
pub(crate) fn ordered_agent_pane_ids_among(
    snapshot: &ClientShellSnapshot,
    spaces: &[(&ClientShellWorkspace, &str)],
    order: AgentListOrder<'_>,
) -> Vec<String> {
    let name = |agent: &ClientShellAgent| {
        super::agent_filter::space_name(spaces, &agent.workspace_id).to_owned()
    };
    let kept = |agent: &&ClientShellAgent| {
        order.space.is_none_or(|space| {
            super::agent_filter::space_name(spaces, &agent.workspace_id) == space
        })
    };
    let asleep =
        |agent: &ClientShellAgent| agent.agent_status == super::status::AgentStatus::Hibernated;
    let viewed = snapshot.agent_view_label.is_some();
    let mut agents = if viewed {
        snapshot
            .agent_order
            .iter()
            .filter_map(|pane_id| {
                snapshot
                    .agents
                    .iter()
                    .find(|agent| agent.pane_id == pane_id.as_str())
            })
            .filter(kept)
            .collect::<Vec<_>>()
    } else {
        snapshot.agents.iter().filter(kept).collect::<Vec<_>>()
    };
    let folded = |agents: &mut Vec<&ClientShellAgent>| {
        if let Some(collapsed) = order.collapsed.filter(|collapsed| !collapsed.is_empty()) {
            agents.retain(|agent| !collapsed.contains(&name(agent)));
        }
    };
    if order.tree {
        folded(&mut agents);
        let urgency = urgency_by_pane(&snapshot.agents);
        let rank = |agent: &ClientShellAgent| {
            let space = super::agent_filter::space_name(spaces, &agent.workspace_id);
            spaces
                .iter()
                .position(|(_, name)| *name == space)
                .unwrap_or(usize::MAX)
        };
        agents.sort_by_key(|agent| {
            (
                rank(agent),
                asleep(agent),
                std::cmp::Reverse(urgency.of(&agent.pane_id)),
            )
        });
    } else if !viewed {
        match order.sort {
            crate::config::AgentPanelSortConfig::Priority => {
                let urgency = urgency_by_pane(&snapshot.agents);
                agents.sort_by_key(|agent| {
                    (
                        asleep(agent),
                        std::cmp::Reverse(urgency.of(&agent.pane_id)),
                        std::cmp::Reverse(agent.state_change_seq),
                    )
                });
            }
            crate::config::AgentPanelSortConfig::Spaces if order.space.is_none() => {
                let ranks = super::agent_groups::first_appearance_ranks(
                    agents.iter().map(|agent| name(agent)),
                );
                if agents.iter().any(|agent| asleep(agent)) {
                    // Hibernated agents sit after the running ones of
                    // their own space; the spaces keep their order.
                    let mut ranked = std::mem::take(&mut agents)
                        .into_iter()
                        .zip(ranks)
                        .collect::<Vec<_>>();
                    ranked.sort_by_key(|(agent, rank)| (*rank, asleep(agent)));
                    agents = ranked.into_iter().map(|(agent, _)| agent).collect();
                } else {
                    super::agent_groups::gather_by_rank(&mut agents, ranks);
                }
                // One space draws no header, so nothing there could be unfolded again.
                if !super::agent_groups::group_starts(agents.iter().map(|agent| name(agent)))
                    .is_empty()
                {
                    folded(&mut agents);
                }
            }
            crate::config::AgentPanelSortConfig::Spaces => {}
        }
    }
    agents
        .into_iter()
        .map(|agent| agent.pane_id.clone())
        .collect()
}

// One argument over the lint's limit: the folds join the source's list.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_agent_panel(
    buffer: &mut Buffer,
    area: Rect,
    endpoint_id: &ClientEndpointId,
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    folds: AgentFolds<'_>,
    agent_scroll: &mut usize,
    reveal_focused_agent: &mut bool,
    hits: &mut ShellHitMap,
) {
    if !render_agent_panel_header(
        buffer,
        area,
        snapshot.agent_view_label.as_deref(),
        config,
        hits,
    ) {
        return;
    }

    let spaces = if snapshot.agents.is_empty() && folds.filter.is_none() {
        Vec::new()
    } else {
        super::agent_filter::space_labels(snapshot)
    };
    let filter = folds
        .filter
        .filter(|filter| filter.space_among(endpoint_id, &spaces).is_some());
    let list_offset = super::agent_filter::render_chips(
        buffer,
        area,
        super::agent_filter::AGENT_PANEL_TITLE_ROWS,
        || super::agent_filter::snapshot_chips(endpoint_id, snapshot, &spaces, filter),
        filter,
        config,
        hits,
    );
    let rows = panel_rows_among(snapshot, config, endpoint_id, folds, &spaces);
    let target = std::mem::take(reveal_focused_agent)
        .then(|| {
            rows.iter()
                .position(|row| matches!(row, PanelRow::Agent(agent) if agent.focused))
        })
        .flatten();
    render_agent_list(
        buffer,
        area,
        list_offset,
        &rows,
        (snapshot.agent_view_label.is_some() || filter.is_some()).then_some(" no matching agents"),
        config,
        agent_scroll,
        hits,
        target,
        PanelRow::lines,
        PanelRow::status,
        |buffer, rect, row, hits| match row {
            PanelRow::Space(header) => {
                if let Some(toggle) = render_space_header(buffer, rect, header, config) {
                    hits.extra
                        .agent_space_headers
                        .push((toggle, header.space.clone()));
                }
            }
            PanelRow::Agent(row) => {
                hits.agents.push((rect, row.pane_id.clone()));
                hits.extra.agent_ages_shown |= render_agent_row(buffer, rect, row, config);
            }
        },
    );
}

pub(crate) fn render_agent_panel_header(
    buffer: &mut Buffer,
    area: Rect,
    agent_view_label: Option<&str>,
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) -> bool {
    if area.height == 0 {
        return false;
    }
    put_text(
        buffer,
        area.x,
        area.y,
        area.width,
        &"─".repeat(area.width as usize),
        Style::default().fg(config.palette.surface_dim),
    );
    if area.height < 2 {
        return false;
    }
    put_text(
        buffer,
        area.x,
        area.y + 1,
        area.width,
        " agents",
        Style::default()
            .fg(config.palette.overlay0)
            .add_modifier(Modifier::BOLD),
    );
    let sort_label = agent_view_label.unwrap_or(match config.agent_panel_sort {
        crate::config::AgentPanelSortConfig::Spaces => "grouped",
        crate::config::AgentPanelSortConfig::Priority => "priority",
    });
    let sort_width = display_width(sort_label).min(area.width);
    let sort_rect = Rect::new(
        area.right().saturating_sub(sort_width),
        area.y + 1,
        sort_width,
        1,
    );
    hits.agent_sort_toggle = if config.mouse_capture && agent_view_label.is_none() {
        sort_rect
    } else {
        Rect::default()
    };
    put_text(
        buffer,
        sort_rect.x,
        sort_rect.y,
        sort_rect.width,
        sort_label,
        Style::default()
            .fg(if agent_view_label.is_some() {
                config.palette.accent
            } else {
                config.palette.overlay0
            })
            .add_modifier(Modifier::BOLD),
    );
    true
}

// Keep the pinned source renderer signature for later ports.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_agent_list<T>(
    buffer: &mut Buffer,
    area: Rect,
    list_offset: u16,
    rows: &[T],
    empty_message: Option<&str>,
    config: &super::ClientShellConfig,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
    reveal: Option<usize>,
    row_lines: impl Fn(&T) -> usize,
    // An agent's status; `None` for a space header.
    status_of: impl Fn(&T) -> Option<AgentStatus>,
    mut render_row: impl FnMut(&mut Buffer, Rect, &T, &mut ShellHitMap),
) {
    let mut body = Rect::new(
        area.x,
        area.y.saturating_add(list_offset),
        area.width,
        area.height.saturating_sub(list_offset),
    );
    hits.agent_body = body;
    if body.is_empty() || rows.is_empty() {
        *agent_scroll = 0;
        if let Some(message) = empty_message.filter(|_| !body.is_empty()) {
            put_text(
                buffer,
                body.x,
                body.y,
                body.width,
                message,
                Style::default()
                    .fg(config.palette.overlay0)
                    .add_modifier(Modifier::DIM),
            );
        }
        return;
    }

    let row_heights = rows
        .iter()
        .map(|row| row_lines(row).max(1).min(u16::MAX as usize) as u16)
        .collect::<Vec<_>>();
    let gaps = rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            rows.get(index + 1).map_or(0, |next| {
                super::agent_groups::gap_between(
                    status_of(row).is_none(),
                    status_of(next).is_none(),
                    config.agents.row_gap,
                )
            })
        })
        .collect::<Vec<_>>();
    let hint = super::scroll_hint::reserve(&mut body, &row_heights, &gaps);
    if let Some(target) = reveal {
        *agent_scroll = super::scroll::list_scroll_start_to_reveal(
            &row_heights,
            &gaps,
            body.height,
            *agent_scroll,
            target,
        );
    }
    let metrics =
        super::scroll::list_scroll_metrics(&row_heights, &gaps, body.height, *agent_scroll);
    hits.agent_max_scroll = metrics.max_offset_from_bottom;
    hits.agent_scroll_metrics = Some(metrics);
    *agent_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);
    let show_scrollbar = metrics.max_offset_from_bottom > 0 && body.width > 1;
    let content_width = body.width.saturating_sub(u16::from(show_scrollbar));
    let mut y = body.y;
    for (index, row) in rows.iter().enumerate().skip(*agent_scroll) {
        let height = row_heights[index].min(body.height);
        if y.saturating_add(height) > body.bottom() {
            break;
        }
        let rect = Rect::new(body.x, y, content_width, height);
        render_row(buffer, rect, row, hits);
        y = y.saturating_add(height).saturating_add(gaps[index]);
    }

    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.agent_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, &config.palette);
    }
    if let Some(hint) = hint {
        let statuses = rows.iter().map(status_of).collect::<Vec<_>>();
        super::scroll_hint::render(buffer, hint, &statuses, metrics, config);
    }
}

#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "agent_nesting_tests.rs"]
mod nesting_tests;

#[cfg(test)]
#[path = "agent_names_tests.rs"]
mod names_tests;

#[cfg(test)]
#[path = "agent_connector_tests.rs"]
mod connector_tests;
