use std::collections::HashSet;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::config::SpaceIdentityMarkStyle;

use super::endpoints::{collapsed_groups_for_endpoint, endpoint_status_presentation};
use super::render::{
    MachineHit, ShellHitMap, ShellRenderState, WorkspaceHit, display_width, put_text,
};
use super::scroll::{list_scroll_metrics, list_scroll_start_to_reveal_in_section};
use super::sidebar_rail::render_rail_mark_row;
use super::sidebar_rail_entries::active_snapshot;
use super::sidebar_render::{displayed_workspace_status, workspace_entries};
use super::snapshot::{
    ClientEndpointId, ClientEndpointStatus, ClientShellSnapshot, ClientShellWorkspace,
};
use super::status::AgentStatus;
use super::workspace::{
    WorkspaceEntry, workspace_active_background, workspace_selection_background,
};

enum RailSpaceRow {
    Machine {
        endpoint_index: usize,
    },
    Workspace {
        endpoint_index: Option<usize>,
        entry: WorkspaceEntry,
    },
}

struct ResolvedRailWorkspace<'a> {
    endpoint_id: ClientEndpointId,
    workspace: &'a ClientShellWorkspace,
    status: AgentStatus,
    focused: bool,
    selected: bool,
    dragged: bool,
    stale: bool,
}

fn collect_rail_space_rows(
    snapshot: &ClientShellSnapshot,
    state: &ShellRenderState<'_>,
) -> Vec<RailSpaceRow> {
    if state.endpoints.len() <= 1 {
        return workspace_entries(snapshot, state.collapsed_groups)
            .into_iter()
            .map(|entry| RailSpaceRow::Workspace {
                endpoint_index: None,
                entry,
            })
            .collect();
    }

    let empty = HashSet::new();
    let mut rows = Vec::new();
    for (endpoint_index, endpoint) in state.endpoints.iter().enumerate() {
        rows.push(RailSpaceRow::Machine { endpoint_index });
        if state.collapsed_endpoints.contains(&endpoint.endpoint_id) {
            continue;
        }
        if let Some(ep_snap) = endpoint.snapshot.as_deref() {
            let collapsed_groups =
                collapsed_groups_for_endpoint(state, &endpoint.endpoint_id).unwrap_or(&empty);
            rows.extend(
                workspace_entries(ep_snap, collapsed_groups)
                    .into_iter()
                    .map(|entry| RailSpaceRow::Workspace {
                        endpoint_index: Some(endpoint_index),
                        entry,
                    }),
            );
        }
    }
    rows
}

fn resolve_rail_workspace<'a>(
    snapshot: &'a ClientShellSnapshot,
    state: &'a ShellRenderState<'a>,
    endpoint_index: Option<usize>,
    entry: WorkspaceEntry,
) -> Option<ResolvedRailWorkspace<'a>> {
    let empty = HashSet::new();
    if let Some(idx) = endpoint_index {
        let endpoint = state.endpoints.get(idx)?;
        let ep_snap = endpoint.snapshot.as_deref()?;
        let workspace = ep_snap.workspaces.get(entry.index)?;
        let collapsed_groups =
            collapsed_groups_for_endpoint(state, &endpoint.endpoint_id).unwrap_or(&empty);
        let status = displayed_workspace_status(ep_snap, workspace, collapsed_groups);
        let endpoint_active = &endpoint.endpoint_id == state.active_endpoint_id;
        let active_focused_id = active_snapshot(state)
            .and_then(|snap| snap.focused_workspace_id.as_deref())
            .filter(|_| endpoint_active);
        let focused = endpoint_active
            && (workspace.focused || active_focused_id == Some(workspace.workspace_id.as_str()));
        let selected = state
            .selected_workspace_id
            .is_some_and(|target| target.matches(&endpoint.endpoint_id, &workspace.workspace_id));
        let dragged =
            endpoint_active && state.dragged_workspace_id == Some(workspace.workspace_id.as_str());
        return Some(ResolvedRailWorkspace {
            endpoint_id: endpoint.endpoint_id.clone(),
            workspace,
            status,
            focused,
            selected,
            dragged,
            stale: endpoint.status != ClientEndpointStatus::Online,
        });
    }

    let workspace = snapshot.workspaces.get(entry.index)?;
    let status = displayed_workspace_status(snapshot, workspace, state.collapsed_groups);
    let focused = workspace.focused
        || snapshot.focused_workspace_id.as_deref() == Some(workspace.workspace_id.as_str());
    let selected = state
        .selected_workspace_id
        .is_some_and(|target| target.matches(state.active_endpoint_id, &workspace.workspace_id));
    let dragged = state.dragged_workspace_id == Some(workspace.workspace_id.as_str());
    Some(ResolvedRailWorkspace {
        endpoint_id: ClientEndpointId::Local,
        workspace,
        status,
        focused,
        selected,
        dragged,
        stale: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_rail_spaces(
    buffer: &mut Buffer,
    workspace_area: Rect,
    center_x: u16,
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    mark_style: SpaceIdentityMarkStyle,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    let show_plus = config.mouse_capture && workspace_area.height >= 2;
    let body = Rect::new(
        workspace_area.x,
        workspace_area.y,
        workspace_area.width,
        workspace_area.height.saturating_sub(u16::from(show_plus)),
    );
    if show_plus {
        let plus_y = workspace_area.bottom().saturating_sub(1);
        put_text(
            buffer,
            center_x,
            plus_y,
            1,
            "+",
            Style::default().fg(palette.overlay0),
        );
        hits.new_workspace = Rect::new(body.x, plus_y, body.width, 1);
    }
    if config.mouse_capture {
        hits.workspace_body = body;
    }

    let reveal_nav = std::mem::take(state.reveal_navigation_workspace) && !body.is_empty();
    let reveal_focus = std::mem::take(state.reveal_focused_workspace) && !body.is_empty();
    let rows = collect_rail_space_rows(snapshot, state);
    let row_heights = vec![1u16; rows.len()];
    let gaps = vec![0u16; rows.len()];
    if reveal_nav || reveal_focus {
        let target = rows.iter().position(|row| match row {
            RailSpaceRow::Machine { .. } => false,
            RailSpaceRow::Workspace {
                endpoint_index,
                entry,
            } => resolve_rail_workspace(snapshot, state, *endpoint_index, *entry).is_some_and(
                |resolved| {
                    if reveal_nav {
                        resolved.selected
                    } else {
                        resolved.focused
                    }
                },
            ),
        });
        if let Some(target) = target {
            *state.workspace_scroll = list_scroll_start_to_reveal_in_section(
                &row_heights,
                &gaps,
                body.height,
                *state.workspace_scroll,
                target,
                |index| matches!(rows[index], RailSpaceRow::Machine { .. }),
            );
        }
    }

    let metrics = list_scroll_metrics(&row_heights, &gaps, body.height, *state.workspace_scroll);
    hits.workspace_max_scroll = metrics.max_offset_from_bottom;
    hits.workspace_scroll_metrics = Some(metrics);
    *state.workspace_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);

    let mut y = body.y;
    for row in rows.iter().skip(*state.workspace_scroll) {
        if y >= body.bottom() {
            break;
        }
        let rect = Rect::new(body.x, y, body.width, 1);
        match row {
            RailSpaceRow::Machine { endpoint_index } => {
                render_rail_machine_row(buffer, rect, *endpoint_index, config, state, hits);
            }
            RailSpaceRow::Workspace {
                endpoint_index,
                entry,
            } => {
                let Some(resolved) =
                    resolve_rail_workspace(snapshot, state, *endpoint_index, *entry)
                else {
                    continue;
                };
                let connector =
                    entry
                        .indented
                        .then_some(if entry.last_child { "└" } else { "├" });
                let bg = if resolved.selected {
                    Some(workspace_selection_background(palette))
                } else if resolved.dragged {
                    Some(palette.surface1)
                } else if resolved.focused {
                    Some(workspace_active_background(
                        palette,
                        state.selected_workspace_id.is_some(),
                    ))
                } else {
                    None
                };
                render_rail_mark_row(
                    buffer,
                    rect,
                    (&resolved.workspace.label, &resolved.workspace.workspace_id),
                    connector,
                    resolved.status,
                    resolved.focused,
                    resolved.stale,
                    bg,
                    mark_style,
                    config.status_indicators,
                    palette,
                );
                if config.mouse_capture {
                    hits.workspaces.push(WorkspaceHit {
                        rect,
                        endpoint_id: resolved.endpoint_id,
                        workspace_id: resolved.workspace.workspace_id.clone(),
                        group_toggle: None,
                    });
                }
            }
        }
        y = y.saturating_add(1);
    }
}

fn render_rail_machine_row(
    buffer: &mut Buffer,
    rect: Rect,
    endpoint_index: usize,
    config: &super::ClientShellConfig,
    state: &ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    let endpoint = &state.endpoints[endpoint_index];
    let collapsed = state.collapsed_endpoints.contains(&endpoint.endpoint_id);
    let active = &endpoint.endpoint_id == state.active_endpoint_id;
    if active && collapsed {
        buffer.set_style(rect, Style::default().bg(palette.active_row_bg));
    }

    let text_style = Style::default().fg(if endpoint.status == ClientEndpointStatus::Online {
        palette.text
    } else {
        palette.overlay0
    });
    let chev = if collapsed { "▸" } else { "▾" };
    put_text(buffer, rect.x, rect.y, 1, chev, text_style);

    let mut status_badge = Rect::default();
    let label_max_x = if !endpoint.endpoint_id.is_local() {
        let (glyph, _, color) = endpoint_status_presentation(endpoint.status, palette);
        let glyph_w = display_width(glyph);
        if glyph_w > 0 && rect.width >= glyph_w.saturating_add(1) {
            let badge_x = rect.right().saturating_sub(glyph_w);
            status_badge = Rect::new(badge_x, rect.y, glyph_w, 1);
            put_text(
                buffer,
                badge_x,
                rect.y,
                glyph_w,
                glyph,
                state.machine_diagnostics.badge_style(
                    endpoint,
                    palette,
                    Style::default().fg(color),
                ),
            );
            badge_x
        } else {
            rect.right()
        }
    } else {
        rect.right()
    };

    let label = if endpoint.endpoint_id.is_local() {
        "L".to_owned()
    } else {
        (endpoint_index + 1).to_string()
    };
    let label_x = rect.x.saturating_add(1);
    let label_w = label_max_x.saturating_sub(label_x);
    put_text(buffer, label_x, rect.y, label_w, &label, text_style);

    if config.mouse_capture {
        hits.machines.push(MachineHit {
            rect,
            status_badge,
            collapse_toggle: Rect::new(rect.x, rect.y, u16::from(rect.width > 1), 1),
            endpoint_id: endpoint.endpoint_id.clone(),
        });
    }
}
