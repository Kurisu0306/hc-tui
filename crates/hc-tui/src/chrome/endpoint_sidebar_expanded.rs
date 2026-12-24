// Derived from herdr src/client/shell/endpoint_sidebar.rs (Apache-2.0).

use std::collections::HashSet;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::endpoints::collapsed_groups_for_endpoint;
use super::render::{
    MachineHit, ShellHitMap, ShellRenderState, WORKSPACE_HEADER_ROWS, WorkspaceHit, put_text,
    put_version_badge,
};
use super::sidebar_render::{
    displayed_workspace_status, render_parent_group_toggle, render_workspace_rows,
    workspace_entries, workspace_rows,
};
use super::sidebar_tab_rows::{ChildArea, child_takes_focus, draw_children, entry_height};
use super::snapshot::{ClientEndpointStatus, ClientShellSnapshot};
use super::spans::{expanded_sidebar_sections, sidebar_section_divider_rect};
use super::status::AgentStatus;
use super::workspace::{WorkspaceEntry, workspace_active_background as active_background};

enum Row {
    Endpoint(usize),
    Workspace {
        endpoint: usize,
        entry: WorkspaceEntry,
    },
}

pub(crate) fn render_expanded(
    buffer: &mut Buffer,
    area: Rect,
    active_snapshot: Option<&ClientShellSnapshot>,
    config: &super::ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    if config.compact_sidebar {
        super::sidebar_compact_expanded::render_compact_expanded_sidebar(
            buffer,
            area,
            active_snapshot,
            config,
            state,
            hits,
        );
        return;
    }
    let palette = &config.palette;
    super::render::render_sidebar_background(buffer, area, palette);
    hits.sidebar_divider = if area.is_empty() {
        Rect::default()
    } else {
        Rect::new(area.right().saturating_sub(1), area.y, 1, area.height)
    };
    let (workspace_area, detail_area) =
        expanded_sidebar_sections(area, state.sidebar_section_split);
    hits.sidebar_section_divider = sidebar_section_divider_rect(area, state.sidebar_section_split);
    put_text(
        buffer,
        workspace_area.x,
        workspace_area.y,
        workspace_area.width,
        " machines",
        Style::default()
            .fg(palette.overlay0)
            .add_modifier(Modifier::BOLD),
    );
    // The version badge shares the header row, right-aligned a cell
    // short of the divider column and never touching `machines`.
    let badge_row = Rect::new(
        workspace_area.x,
        workspace_area.y,
        workspace_area.width.saturating_sub(1),
        1,
    );
    hits.update_badge = put_version_badge(
        buffer,
        badge_row,
        workspace_area.x.saturating_add(10),
        state.update_badge,
        palette,
    );

    let empty_collapsed_groups = HashSet::new();

    let mut rows = Vec::new();
    for (endpoint_index, endpoint) in state.endpoints.iter().enumerate() {
        rows.push(Row::Endpoint(endpoint_index));
        if state.collapsed_endpoints.contains(&endpoint.endpoint_id) {
            continue;
        }
        if let Some(snapshot) = endpoint.snapshot.as_deref() {
            let collapsed_groups = collapsed_groups_for_endpoint(state, &endpoint.endpoint_id)
                .unwrap_or(&empty_collapsed_groups);
            rows.extend(
                workspace_entries(snapshot, collapsed_groups)
                    .into_iter()
                    .map(|entry| Row::Workspace {
                        endpoint: endpoint_index,
                        entry,
                    }),
            );
        }
    }
    let mut body = Rect::new(
        workspace_area.x,
        workspace_area.y.saturating_add(WORKSPACE_HEADER_ROWS),
        workspace_area.width,
        workspace_area
            .height
            .saturating_sub(WORKSPACE_HEADER_ROWS + 1),
    );
    hits.workspace_body = body;
    // Child rows fit below a machine heading, so a workspace's entry and
    // its heading always show together and the focused entry stays visible.
    let mut child_budget = body.height.saturating_sub(1);
    let heights_in = |child_budget: u16| {
        rows.iter()
            .map(|row| match row {
                Row::Endpoint(_) => 1,
                Row::Workspace { endpoint, entry } => {
                    let endpoint = &state.endpoints[*endpoint];
                    let collapsed_groups =
                        collapsed_groups_for_endpoint(state, &endpoint.endpoint_id)
                            .unwrap_or(&empty_collapsed_groups);
                    endpoint
                        .snapshot
                        .as_deref()
                        .and_then(|snapshot| {
                            let workspace = snapshot.workspaces.get(entry.index)?;
                            let status =
                                displayed_workspace_status(snapshot, workspace, collapsed_groups);
                            let rows =
                                workspace_rows(workspace, status, entry.indented, &config.spaces);
                            let own = rows.len().max(1).min(u16::MAX as usize) as u16;
                            Some(entry_height(config, snapshot, workspace, own, child_budget).0)
                        })
                        .unwrap_or(1)
                }
            })
            .collect::<Vec<_>>()
    };
    let mut row_heights = heights_in(child_budget);
    let gaps = rows
        .iter()
        .enumerate()
        .map(|(index, row)| match (row, rows.get(index + 1)) {
            (
                Row::Workspace { endpoint, .. },
                Some(Row::Workspace {
                    endpoint: next_endpoint,
                    entry,
                }),
            ) if endpoint == next_endpoint => u16::from(!entry.indented) * config.spaces.row_gap,
            _ => 0,
        })
        .collect::<Vec<_>>();
    let hint = super::scroll_hint::reserve(&mut body, &row_heights, &gaps);
    if hint.is_some() && config.workspace_tab_rows {
        // Child rows fit what the hint leaves.
        child_budget = body.height.saturating_sub(1);
        row_heights = heights_in(child_budget);
    }
    let reveal_navigation = !body.is_empty() && std::mem::take(state.reveal_navigation_workspace);
    let reveal_focus = !body.is_empty() && std::mem::take(state.reveal_focused_workspace);
    if reveal_navigation || reveal_focus {
        let selected_row = rows.iter().position(|row| match row {
            Row::Workspace { endpoint, entry } => {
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
            Row::Endpoint(_) => false,
        });
        if let Some(selected_row) = selected_row {
            *state.workspace_scroll = super::scroll::list_scroll_start_to_reveal_in_section(
                &row_heights,
                &gaps,
                body.height,
                *state.workspace_scroll,
                selected_row,
                |index| matches!(rows[index], Row::Endpoint(_)),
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
    for (row_index, row) in rows.iter().enumerate().skip(*state.workspace_scroll) {
        match row {
            Row::Endpoint(index) => {
                if y >= body.bottom() {
                    break;
                }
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
                y = y
                    .saturating_add(1)
                    .saturating_add(gaps.get(row_index).copied().unwrap_or(0));
            }
            Row::Workspace { endpoint, entry } => {
                let endpoint_index = *endpoint;
                let endpoint = &state.endpoints[endpoint_index];
                let Some(snapshot) = endpoint.snapshot.as_deref() else {
                    continue;
                };
                let Some(workspace) = snapshot.workspaces.get(entry.index) else {
                    continue;
                };
                let collapsed_groups = collapsed_groups_for_endpoint(state, &endpoint.endpoint_id)
                    .unwrap_or(&empty_collapsed_groups);
                let status = displayed_workspace_status(snapshot, workspace, collapsed_groups);
                let tokens = workspace_rows(workspace, status, entry.indented, &config.spaces);
                let height = (tokens.len().max(1).min(u16::MAX as usize) as u16).min(body.height);
                let (total, children) =
                    entry_height(config, snapshot, workspace, height, child_budget);
                if y.saturating_add(total) > body.bottom() {
                    break;
                }
                let rect = Rect::new(body.x, y, content_width, height);
                let nested = Rect::new(
                    rect.x.saturating_add(2),
                    rect.y,
                    rect.width.saturating_sub(2),
                    rect.height,
                );
                let current =
                    &endpoint.endpoint_id == state.active_endpoint_id && workspace.focused;
                let navigating = state.selected_workspace_id.is_some();
                let selected = state.selected_workspace_id.is_some_and(|target| {
                    target.matches(&endpoint.endpoint_id, &workspace.workspace_id)
                });
                render_workspace_rows(
                    buffer,
                    nested,
                    status,
                    config.status_indicators,
                    entry,
                    tokens,
                    (current, !child_takes_focus(&children)),
                    selected,
                    navigating,
                    false,
                    palette,
                );
                if endpoint.status != ClientEndpointStatus::Online {
                    buffer.set_style(
                        rect,
                        Style::default()
                            .fg(palette.overlay0)
                            .add_modifier(Modifier::DIM),
                    );
                }
                let area = ChildArea {
                    draw: nested,
                    hit: rect,
                    entry,
                    endpoint_id: &endpoint.endpoint_id,
                    dim: endpoint.status != ClientEndpointStatus::Online,
                    rail: !entry.indented
                        && matches!(
                            rows.get(row_index + 1),
                            Some(Row::Workspace { endpoint: next_endpoint, entry: next })
                                if *next_endpoint == endpoint_index && next.indented
                        ),
                    highlight: current.then(|| active_background(palette, navigating)),
                };
                draw_children(buffer, hits, &children, area, config);
                let group_toggle = render_parent_group_toggle(
                    buffer,
                    rect,
                    snapshot,
                    entry.index,
                    collapsed_groups,
                    palette,
                );
                hits.workspaces.push(WorkspaceHit {
                    rect,
                    endpoint_id: endpoint.endpoint_id.clone(),
                    workspace_id: workspace.workspace_id.clone(),

                    group_toggle,
                });
                y = y
                    .saturating_add(total)
                    .saturating_add(gaps.get(row_index).copied().unwrap_or(0));
            }
        }
    }
    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.workspace_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, palette);
    }
    if let Some(hint) = hint {
        let statuses = rows
            .iter()
            .map(|row| {
                let Row::Workspace { endpoint, entry } = row else {
                    return None;
                };
                let endpoint = &state.endpoints[*endpoint];
                let snapshot = endpoint.snapshot.as_deref()?;
                let workspace = snapshot.workspaces.get(entry.index)?;
                if endpoint.status != ClientEndpointStatus::Online {
                    return Some(AgentStatus::Unknown);
                }
                let collapsed_groups = collapsed_groups_for_endpoint(state, &endpoint.endpoint_id)
                    .unwrap_or(&empty_collapsed_groups);
                Some(displayed_workspace_status(
                    snapshot,
                    workspace,
                    collapsed_groups,
                ))
            })
            .collect::<Vec<_>>();
        super::scroll_hint::render(buffer, hint, &statuses, metrics, config);
    }

    super::endpoint_sidebar_footer::render_machines_footer(
        buffer,
        workspace_area,
        config,
        state,
        hits,
    );
    super::endpoint_agents::render_expanded(
        buffer,
        detail_area,
        active_snapshot.and_then(|snapshot| snapshot.agent_view_label.as_deref()),
        state.endpoints,
        state.active_endpoint_id,
        config,
        state.agent_folds,
        state.agent_scroll,
        state.reveal_focused_agent,
        state.active_worker_popup,
        hits,
    );
    hits.sidebar_toggle = Rect::new(
        area.right().saturating_sub(2),
        area.bottom().saturating_sub(1),
        u16::from(area.width > 1),
        u16::from(area.height > 0),
    );
    put_text(
        buffer,
        hits.sidebar_toggle.x,
        hits.sidebar_toggle.y,
        hits.sidebar_toggle.width,
        "«",
        Style::default().fg(palette.overlay0),
    );
}
