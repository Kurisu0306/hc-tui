// Derived from herdr src/client/shell/agent_sidebar.rs (Apache-2.0).

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

pub(crate) use super::agent_order::{
    AgentListOrder, ordered_agent_pane_ids, ordered_agent_pane_ids_among, ordered_agent_pane_ids_in,
};
pub(crate) use super::agent_rows::{
    AgentRow, PanelRow, RowKind, SpaceHeader, render_agent_row, render_space_header,
};
#[cfg(test)]
pub(crate) use super::agent_rows::{agent_row, panel_rows};
use super::render::{ShellHitMap, display_width, put_text};
use super::snapshot::{ClientEndpointId, ClientShellSnapshot};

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

    let spaces = if snapshot.agents.is_empty() && folds.filter.is_none() {
        Vec::new()
    } else {
        super::agent_filter::space_labels(snapshot)
    };
    // A single machine's panel is the local one's.
    let endpoint_id = &ClientEndpointId::Local;
    let filter = folds
        .filter
        .filter(|filter| filter.space_among(endpoint_id, &spaces).is_some());
    let header_rows = super::agent_filter::render_chips(
        buffer,
        area,
        super::agent_filter::AGENT_PANEL_TITLE_ROWS,
        || super::agent_filter::snapshot_chips(endpoint_id, snapshot, &spaces, filter),
        filter,
        config,
        hits,
    );
    let rows = super::agent_rows::panel_rows_among(snapshot, config, folds, &spaces);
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
        header_rows,
        config.agents.row_gap,
        &rows,
        (snapshot.agent_view_label.is_some() || filter.is_some()).then_some(" no matching agents"),
        config,
        agent_scroll,
        hits,
        target,
        PanelRow::lines,
        PanelRow::kind,
        PanelRow::is_open_header,
        |buffer, rect, row, hits| match row {
            PanelRow::Agent(row) => {
                if config.mouse_capture
                    && row.parent_toggle.is_some()
                    && let Some(toggle) = super::agent_rows::helper_toggle_rect(rect)
                {
                    hits.extra.agent_helper_toggles.push((
                        toggle,
                        ClientEndpointId::Local,
                        row.pane_id.clone(),
                    ));
                }
                hits.agents.push((rect, row.pane_id.clone()));
                hits.extra.agent_ages_shown |= render_agent_row(buffer, rect, row, config);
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

/// Draws the list under a panel's `header_rows`, with `row_gap` blank lines
/// between agents (space headers keep their own distance, see
/// `agent_groups::gap_between`), and under a list that does not fit, what is
/// out of view.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_agent_list<T>(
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
    row_kind: impl Fn(&T) -> RowKind,
    is_open_header: impl Fn(&T) -> bool,
    mut render_row: impl FnMut(&mut Buffer, Rect, &T, &mut ShellHitMap),
) {
    let mut body = Rect::new(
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
        .map(|(index, row)| {
            rows.get(index + 1).map_or(0, |next| {
                super::agent_groups::gap_between(
                    row_kind(row) == RowKind::Header,
                    row_kind(next) == RowKind::Header,
                    row_gap,
                )
            })
        })
        .collect::<Vec<_>>();
    // The compact sidebar spends no line on it.
    let hint = (!config.compact_sidebar)
        .then(|| super::scroll_hint::reserve(&mut body, &row_heights, &gaps))
        .flatten();
    if let Some(target) = reveal {
        *agent_scroll = super::scroll::list_scroll_start_to_reveal_in_section(
            &row_heights,
            &gaps,
            body.height,
            *agent_scroll,
            target,
            |index| is_open_header(&rows[index]),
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
        let mut rect = Rect::new(body.x, y, content_width, height);
        if !config.compact_sidebar
            && row_kind(row) == RowKind::Header
            && rect.bottom() == area.bottom()
        {
            // The end of the sidebar's last line is its own fold control.
            rect.width = rect.width.saturating_sub(2);
        }
        render_row(buffer, rect, row, hits);
        y = y.saturating_add(height).saturating_add(gaps[index]);
    }

    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.agent_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, &config.palette);
    }
    if let Some(hint) = hint {
        let statuses = rows
            .iter()
            .map(|row| match row_kind(row) {
                RowKind::Agent(status) => Some(status),
                RowKind::Header | RowKind::Note => None,
            })
            .collect::<Vec<_>>();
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
