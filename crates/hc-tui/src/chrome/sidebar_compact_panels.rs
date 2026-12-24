//! Single-endpoint compact sidebar and compact agents panel pipelines.

use ratatui::{buffer::Buffer, layout::Rect};

use super::agent_folds::AgentFolds;
use super::agent_rows::PanelRow;
use super::render::{ShellHitMap, ShellRenderState, WorkspaceHit};
use super::sidebar_compact::{
    CompactRenderContext, compact_sidebar_geometry, compact_snapshot_agent_counts,
};
use super::sidebar_compact_agent_row::{render_compact_agent_row, snapshot_agent_meta};
use super::sidebar_compact_chrome::{
    render_compact_agent_panel_header, render_compact_footer, render_compact_sidebar_toggle,
    render_compact_spaces_heading, render_compact_top_search_bar, render_panel_row_chrome,
};
use super::sidebar_compact_workspace_row::{CompactWorkspaceFlags, render_compact_workspace_row};
use super::sidebar_render::{displayed_workspace_status, workspace_entries};
use super::snapshot::{ClientEndpointId, ClientShellSnapshot};

/// Render the single-endpoint expanded sidebar in Phase 3 compact layout.
pub(super) fn render_compact_sidebar(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    super::render::render_sidebar_background(buffer, area, palette);
    let geom = compact_sidebar_geometry(
        area,
        config.compact_search_bar_enabled(),
        state.sidebar_section_split,
    );
    hits.sidebar_divider = geom.divider;
    hits.sidebar_section_divider = geom.section_divider;

    let has_toggle = area.width > 1 && area.height > 0;
    render_compact_top_search_bar(buffer, geom.top_bar, has_toggle, config, hits);
    render_compact_spaces_heading(buffer, geom.workspace_area, " spaces", config, hits);

    let entries = workspace_entries(snapshot, state.collapsed_groups);
    let body = Rect::new(
        geom.workspace_area.x,
        geom.workspace_area.y.saturating_add(1),
        geom.workspace_area.width,
        geom.workspace_area.height.saturating_sub(1),
    );
    hits.workspace_body = body;

    let row_heights = vec![1u16; entries.len()];
    let gaps = vec![0u16; entries.len()];
    let mut metrics = super::scroll::list_scroll_metrics(
        &row_heights,
        &gaps,
        body.height,
        *state.workspace_scroll,
    );
    let reveal_navigation = !body.is_empty() && std::mem::take(state.reveal_navigation_workspace);
    let reveal_focus = !body.is_empty() && std::mem::take(state.reveal_focused_workspace);
    if (reveal_navigation || reveal_focus)
        && let Some(target) = entries.iter().position(|entry| {
            let workspace = &snapshot.workspaces[entry.index];
            if reveal_navigation {
                state.selected_workspace_id.is_some_and(|target| {
                    target.matches(state.active_endpoint_id, &workspace.workspace_id)
                })
            } else {
                workspace.focused
            }
        })
    {
        *state.workspace_scroll = super::scroll::list_scroll_start_to_reveal(
            &row_heights,
            &gaps,
            body.height,
            *state.workspace_scroll,
            target,
        );
        metrics = super::scroll::list_scroll_metrics(
            &row_heights,
            &gaps,
            body.height,
            *state.workspace_scroll,
        );
    }
    hits.workspace_max_scroll = metrics.max_offset_from_bottom;
    hits.workspace_scroll_metrics = Some(metrics);
    *state.workspace_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);

    let show_scrollbar = metrics.max_offset_from_bottom > 0 && body.width > 1;
    let content_width = body.width.saturating_sub(u16::from(show_scrollbar));
    let mut y = body.y;
    for entry in entries.iter().skip(*state.workspace_scroll) {
        if y >= body.bottom() {
            break;
        }
        let Some(workspace) = snapshot.workspaces.get(entry.index) else {
            continue;
        };
        let status = displayed_workspace_status(snapshot, workspace, state.collapsed_groups);
        let rect = Rect::new(body.x, y, content_width, 1);
        let selected = state.selected_workspace_id.is_some_and(|target| {
            target.matches(state.active_endpoint_id, &workspace.workspace_id)
        });
        let dragged = state.dragged_workspace_id == Some(workspace.workspace_id.as_str());
        let group_toggle = render_compact_workspace_row(
            buffer,
            rect,
            rect,
            snapshot,
            entry,
            workspace,
            CompactWorkspaceFlags {
                status,
                focused: workspace.focused,
                selected,
                navigating: state.selected_workspace_id.is_some(),
                dragged,
                stale: false,
            },
            config.status_indicators,
            config.effective_space_identity_marks(),
            state.collapsed_groups,
            palette,
        );
        hits.workspaces.push(WorkspaceHit {
            rect,
            endpoint_id: ClientEndpointId::Local,
            workspace_id: workspace.workspace_id.clone(),
            group_toggle,
        });
        y = y.saturating_add(1);
    }

    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.workspace_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, palette);
    }

    if let Some(row) = state
        .workspace_drop_indicator_row
        .filter(|row| *row >= body.y && *row < body.bottom())
    {
        super::render::put_text(
            buffer,
            body.x,
            row,
            body.width,
            &"─".repeat(body.width as usize),
            ratatui::style::Style::default().fg(palette.accent),
        );
    }

    render_compact_footer(buffer, geom.footer, state, config, hits);
    render_compact_agent_panel(
        buffer,
        geom.detail_area,
        snapshot,
        config,
        &state.agent_folds,
        state.agent_scroll,
        state.reveal_focused_agent,
        state.active_worker_popup,
        state.compact,
        hits,
    );
    render_compact_sidebar_toggle(buffer, area, &geom, config, hits);
}

/// Render the single-endpoint compact agents panel.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_compact_agent_panel(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    folds: &AgentFolds<'_>,
    agent_scroll: &mut usize,
    reveal_focused_agent: &mut bool,
    active_worker_popup: Option<&str>,
    compact: CompactRenderContext<'_>,
    hits: &mut ShellHitMap,
) {
    let counts = compact_snapshot_agent_counts(snapshot);
    if !render_compact_agent_panel_header(
        buffer,
        area,
        snapshot.agent_view_label.as_deref(),
        counts,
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
    super::agents::render_agent_list(
        buffer,
        area,
        2,
        0,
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
        PanelRow::kind,
        PanelRow::is_open_header,
        |buffer, rect, row, hits| match row {
            PanelRow::Agent(row) => {
                if let Some(meta) = snapshot_agent_meta(snapshot, &row.pane_id) {
                    let toggle = render_compact_agent_row(
                        buffer,
                        rect,
                        row,
                        &ClientEndpointId::Local,
                        meta,
                        None,
                        false,
                        config,
                        compact,
                    );
                    if config.mouse_capture
                        && let Some(toggle_rect) = toggle
                    {
                        hits.extra.agent_helper_toggles.push((
                            toggle_rect,
                            ClientEndpointId::Local,
                            row.pane_id.clone(),
                        ));
                    }
                }
                hits.agents.push((rect, row.pane_id.clone()));
            }
            other => render_panel_row_chrome(buffer, rect, other, config, hits),
        },
    );
}
