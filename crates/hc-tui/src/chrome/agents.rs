// Derived from herdr src/client/shell/agent_sidebar.rs (Apache-2.0).

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

#[cfg(test)]
pub(crate) use super::agent_rows::panel_rows;
pub(super) use super::agent_rows::render_space_header;
pub(crate) use super::agent_rows::{AgentRow, PanelRow, agent_row, render_agent_row};
use super::agent_urgency::urgency_by_pane;
use super::render::{ShellHitMap, display_width, put_text};
use super::snapshot::ClientShellSnapshot;

pub(crate) fn ordered_agent_pane_ids(
    snapshot: &ClientShellSnapshot,
    sort: crate::config::AgentPanelSortConfig,
) -> Vec<String> {
    if snapshot.agent_view_label.is_some() {
        return snapshot
            .agent_order
            .iter()
            .filter(|pane_id| {
                snapshot
                    .agents
                    .iter()
                    .any(|agent| agent.pane_id == pane_id.as_str())
            })
            .cloned()
            .collect();
    }
    let mut agents = snapshot.agents.iter().collect::<Vec<_>>();
    if sort == crate::config::AgentPanelSortConfig::Priority {
        let urgency = urgency_by_pane(&snapshot.agents);
        agents.sort_by_key(|agent| {
            (
                std::cmp::Reverse(urgency.of(&agent.pane_id)),
                std::cmp::Reverse(agent.state_change_seq),
            )
        });
    }
    agents
        .into_iter()
        .map(|agent| agent.pane_id.clone())
        .collect()
}

// One argument over the lint's limit: the fold set joins the source's list.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn render_agent_panel(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    folded: &std::collections::HashSet<String>,
    agent_scroll: &mut usize,
    reveal_focused_agent: &mut bool,
    hits: &mut ShellHitMap,
) {
    render_agent_panel_with_folds(
        buffer,
        area,
        snapshot,
        config,
        &super::agent_folds::AgentFolds::from_local(folded),
        agent_scroll,
        reveal_focused_agent,
        None,
        hits,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_agent_panel_with_folds(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    folds: &super::agent_folds::AgentFolds<'_>,
    agent_scroll: &mut usize,
    reveal_focused_agent: &mut bool,
    active_worker_popup: Option<&str>,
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

    let rows = super::agent_rows::panel_rows_with_folds(snapshot, config, folds);
    let target = std::mem::take(reveal_focused_agent)
        .then(|| {
            active_worker_popup
                .and_then(|worker| {
                    rows.iter().position(
                        |row| matches!(row, PanelRow::Agent(agent) if agent.pane_id == worker),
                    )
                })
                .or_else(|| {
                    rows.iter()
                        .position(|row| matches!(row, PanelRow::Agent(agent) if agent.focused))
                        .or_else(|| rows.iter().position(PanelRow::encloses_focused))
                })
        })
        .flatten();
    render_agent_list(
        buffer,
        area,
        &rows,
        snapshot
            .agent_view_label
            .as_ref()
            .map(|_| " no matching agents"),
        config,
        agent_scroll,
        hits,
        target,
        PanelRow::lines,
        PanelRow::is_open_header,
        |buffer, rect, row, hits| match row {
            PanelRow::Agent(row) => {
                if config.mouse_capture
                    && row.parent_toggle.is_some()
                    && let Some(toggle) = super::agent_rows::helper_toggle_rect(rect)
                {
                    hits.extra.agent_helper_toggles.push((
                        toggle,
                        super::snapshot::ClientEndpointId::Local,
                        row.pane_id.clone(),
                    ));
                }
                hits.agents.push((rect, row.pane_id.clone()));
                render_agent_row(buffer, rect, row, config);
            }
            other => {
                super::sidebar_compact_chrome::render_panel_row_chrome(
                    buffer, rect, other, config, hits,
                );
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
    rows: &[T],
    empty_message: Option<&str>,
    config: &super::ClientShellConfig,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
    reveal: Option<usize>,
    row_lines: impl Fn(&T) -> usize,
    is_header: impl Fn(&T) -> bool,
    render_row: impl FnMut(&mut Buffer, Rect, &T, &mut ShellHitMap),
) {
    render_agent_list_with_layout(
        buffer,
        area,
        3,
        config.agents.row_gap,
        rows,
        empty_message,
        config,
        agent_scroll,
        hits,
        reveal,
        row_lines,
        is_header,
        render_row,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_agent_list_with_layout<T>(
    buffer: &mut Buffer,
    area: Rect,
    header_rows: u16,
    row_gap: u16,
    rows: &[T],
    empty_message: Option<&str>,
    config: &super::ClientShellConfig,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
    reveal: Option<usize>,
    row_lines: impl Fn(&T) -> usize,
    is_header: impl Fn(&T) -> bool,
    mut render_row: impl FnMut(&mut Buffer, Rect, &T, &mut ShellHitMap),
) {
    let body = Rect::new(
        area.x,
        area.y.saturating_add(header_rows),
        area.width,
        area.height.saturating_sub(header_rows),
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
        .map(|(index, _)| if index + 1 < rows.len() { row_gap } else { 0 })
        .collect::<Vec<_>>();
    if let Some(target) = reveal {
        *agent_scroll = super::scroll::list_scroll_start_to_reveal_in_section(
            &row_heights,
            &gaps,
            body.height,
            *agent_scroll,
            target,
            |index| is_header(&rows[index]),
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
        y = y
            .saturating_add(height)
            .saturating_add(if index + 1 < rows.len() { row_gap } else { 0 });
    }

    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.agent_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, &config.palette);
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
