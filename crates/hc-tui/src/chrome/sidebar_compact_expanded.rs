//! Multi-endpoint compact expanded sidebar pipeline.

use std::collections::HashSet;

use ratatui::{buffer::Buffer, layout::Rect};

use super::endpoints::collapsed_groups_for_endpoint;
use super::render::{MachineHit, ShellHitMap, ShellRenderState, WorkspaceHit};
use super::sidebar_compact::compact_sidebar_geometry;
use super::sidebar_compact_chrome::{
    render_compact_footer, render_compact_sidebar_toggle, render_compact_spaces_heading,
    render_compact_top_search_bar,
};
use super::sidebar_compact_workspace_row::{CompactWorkspaceFlags, render_compact_workspace_row};
use super::sidebar_render::{displayed_workspace_status, workspace_entries};
use super::snapshot::{ClientEndpointStatus, ClientShellSnapshot};
use super::workspace::WorkspaceEntry;

enum CompactExpandedRow {
    Endpoint(usize),
    Workspace {
        endpoint: usize,
        entry: WorkspaceEntry,
    },
}

/// Render the multi-endpoint expanded sidebar in Phase 3 compact layout.
pub(super) fn render_compact_expanded_sidebar(
    buffer: &mut Buffer,
    area: Rect,
    active_snapshot: Option<&ClientShellSnapshot>,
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
    render_compact_spaces_heading(buffer, geom.workspace_area, " machines", config, hits);

    let empty_collapsed_groups = HashSet::new();
    let mut rows = Vec::new();
    for (endpoint_index, endpoint) in state.endpoints.iter().enumerate() {
        rows.push(CompactExpandedRow::Endpoint(endpoint_index));
        if state.collapsed_endpoints.contains(&endpoint.endpoint_id) {
            continue;
        }
        if let Some(snapshot) = endpoint.snapshot.as_deref() {
            let collapsed_groups = collapsed_groups_for_endpoint(state, &endpoint.endpoint_id)
                .unwrap_or(&empty_collapsed_groups);
            rows.extend(
                workspace_entries(snapshot, collapsed_groups)
                    .into_iter()
                    .map(|entry| CompactExpandedRow::Workspace {
                        endpoint: endpoint_index,
                        entry,
                    }),
            );
        }
    }

    let body = Rect::new(
        geom.workspace_area.x,
        geom.workspace_area.y.saturating_add(1),
        geom.workspace_area.width,
        geom.workspace_area.height.saturating_sub(1),
    );
    hits.workspace_body = body;

    let row_heights = vec![1u16; rows.len()];
    let gaps = vec![0u16; rows.len()];
    let reveal_navigation = !body.is_empty() && std::mem::take(state.reveal_navigation_workspace);
    let reveal_focus = !body.is_empty() && std::mem::take(state.reveal_focused_workspace);
    if reveal_navigation || reveal_focus {
        let target = rows.iter().position(|row| match row {
            CompactExpandedRow::Workspace { endpoint, entry } => {
                let endpoint = &state.endpoints[*endpoint];
                endpoint
                    .snapshot
                    .as_deref()
                    .and_then(|snapshot| snapshot.workspaces.get(entry.index))
                    .is_some_and(|workspace| {
                        if reveal_navigation {
                            state.selected_workspace_id.is_some_and(|target| {
                                target.matches(&endpoint.endpoint_id, &workspace.workspace_id)
                            })
                        } else {
                            &endpoint.endpoint_id == state.active_endpoint_id
                                && active_snapshot.is_some_and(|snapshot| {
                                    snapshot.focused_workspace_id.as_deref()
                                        == Some(workspace.workspace_id.as_str())
                                })
                        }
                    })
            }
            CompactExpandedRow::Endpoint(_) => false,
        });
        if let Some(target) = target {
            *state.workspace_scroll = super::scroll::list_scroll_start_to_reveal_in_section(
                &row_heights,
                &gaps,
                body.height,
                *state.workspace_scroll,
                target,
                |index| matches!(rows[index], CompactExpandedRow::Endpoint(_)),
            );
        }
    }

    let metrics = super::scroll::list_scroll_metrics(
        &row_heights,
        &gaps,
        body.height,
        *state.workspace_scroll,
    );
    hits.workspace_max_scroll = metrics.max_offset_from_bottom;
    hits.workspace_scroll_metrics = Some(metrics);
    *state.workspace_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);

    let show_scrollbar = metrics.max_offset_from_bottom > 0 && body.width > 1;
    let content_width = body.width.saturating_sub(u16::from(show_scrollbar));
    let mut y = body.y;
    for row in rows.iter().skip(*state.workspace_scroll) {
        if y >= body.bottom() {
            break;
        }
        match row {
            CompactExpandedRow::Endpoint(index) => {
                let endpoint = &state.endpoints[*index];
                let rect = Rect::new(body.x, y, content_width, 1);
                let collapsed = state.collapsed_endpoints.contains(&endpoint.endpoint_id);
                let marker = if collapsed { "▸" } else { "▾" };
                let status_badge = super::endpoint_sidebar_row::render_endpoint_row(
                    buffer,
                    rect,
                    marker,
                    endpoint,
                    collapsed && &endpoint.endpoint_id == state.active_endpoint_id,
                    state.machine_diagnostics,
                    palette,
                );
                hits.machines.push(MachineHit {
                    rect,
                    status_badge,
                    collapse_toggle: Rect::new(
                        rect.x.saturating_add(1),
                        rect.y,
                        u16::from(rect.width > 1),
                        1,
                    ),
                    endpoint_id: endpoint.endpoint_id.clone(),
                });
                y = y.saturating_add(1);
            }
            CompactExpandedRow::Workspace { endpoint, entry } => {
                let endpoint = &state.endpoints[*endpoint];
                let Some(snapshot) = endpoint.snapshot.as_deref() else {
                    continue;
                };
                let Some(workspace) = snapshot.workspaces.get(entry.index) else {
                    continue;
                };
                let collapsed_groups = collapsed_groups_for_endpoint(state, &endpoint.endpoint_id)
                    .unwrap_or(&empty_collapsed_groups);
                let status = displayed_workspace_status(snapshot, workspace, collapsed_groups);
                let rect = Rect::new(body.x, y, content_width, 1);
                let nested = Rect::new(
                    rect.x.saturating_add(2),
                    rect.y,
                    rect.width.saturating_sub(2),
                    1,
                );
                let endpoint_active = &endpoint.endpoint_id == state.active_endpoint_id;
                let selected = state.selected_workspace_id.is_some_and(|target| {
                    target.matches(&endpoint.endpoint_id, &workspace.workspace_id)
                });
                let group_toggle = render_compact_workspace_row(
                    buffer,
                    rect,
                    nested,
                    snapshot,
                    entry,
                    workspace,
                    CompactWorkspaceFlags {
                        status,
                        focused: endpoint_active && workspace.focused,
                        selected,
                        navigating: state.selected_workspace_id.is_some(),
                        dragged: false,
                        stale: endpoint.status != ClientEndpointStatus::Online,
                    },
                    config.status_indicators,
                    config.effective_space_identity_marks(),
                    collapsed_groups,
                    palette,
                );
                hits.workspaces.push(WorkspaceHit {
                    rect,
                    endpoint_id: endpoint.endpoint_id.clone(),
                    workspace_id: workspace.workspace_id.clone(),
                    group_toggle,
                });
                y = y.saturating_add(1);
            }
        }
    }

    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.workspace_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, palette);
    }

    render_compact_footer(buffer, geom.footer, state, config, hits);
    super::endpoint_agents::render_expanded_with_compact(
        buffer,
        geom.detail_area,
        active_snapshot.and_then(|snapshot| snapshot.agent_view_label.as_deref()),
        state.endpoints,
        state.active_endpoint_id,
        config,
        state.agent_folds,
        state.agent_scroll,
        state.reveal_focused_agent,
        state.active_worker_popup,
        Some(state.compact),
        hits,
    );
    render_compact_sidebar_toggle(buffer, area, &geom, config, hits);
}

/// Render a single multi-endpoint agent row in compact mode and record helper toggle hits.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_compact_endpoint_agent_entry(
    buffer: &mut Buffer,
    rect: Rect,
    endpoint_id: &super::snapshot::ClientEndpointId,
    agent: &super::agent_rows::AgentRow,
    machine_label: Option<&str>,
    stale: bool,
    endpoints: &[super::snapshot::ClientShellEndpoint],
    config: &super::ClientShellConfig,
    compact: super::sidebar_compact::CompactRenderContext<'_>,
    hits: &mut ShellHitMap,
) {
    let meta = endpoints
        .iter()
        .find(|endpoint| &endpoint.endpoint_id == endpoint_id)
        .and_then(|endpoint| endpoint.snapshot.as_deref())
        .and_then(|snapshot| {
            super::sidebar_compact_agent_row::snapshot_agent_meta(snapshot, &agent.pane_id)
        });
    if let Some(meta) = meta {
        let toggle = super::sidebar_compact_agent_row::render_compact_agent_row(
            buffer,
            rect,
            agent,
            endpoint_id,
            meta,
            machine_label,
            stale,
            config,
            compact,
        );
        if config.mouse_capture
            && let Some(toggle_rect) = toggle
        {
            hits.extra.agent_helper_toggles.push((
                toggle_rect,
                endpoint_id.clone(),
                agent.pane_id.clone(),
            ));
        }
    }
    hits.endpoint_agents
        .push((rect, endpoint_id.clone(), agent.pane_id.clone()));
}
