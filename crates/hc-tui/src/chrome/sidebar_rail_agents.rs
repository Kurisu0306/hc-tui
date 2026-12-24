use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::config::SpaceIdentityMarkStyle;

use super::render::{ShellHitMap, ShellRenderState, put_segment, put_text};
use super::scroll::{list_scroll_metrics, list_scroll_start_to_reveal_in_section};
use super::sidebar_rail::render_rail_mark_row;
use super::sidebar_rail_entries::{
    RailAgentItem, collect_rail_agent_items, format_rail_blocked_badge, format_rail_helper_summary,
    format_rail_pinned_count,
};
use super::snapshot::ClientShellSnapshot;
use super::space_marks::{render_space_mark_cell, space_identity_mark};
use super::status::{AgentStatus, status_color, status_icon};

pub(super) fn render_rail_agents(
    buffer: &mut Buffer,
    agent_area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    mark_style: SpaceIdentityMarkStyle,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    let (blocked, items) = collect_rail_agent_items(snapshot, config, state);
    if agent_area.is_empty() {
        *state.reveal_focused_agent = false;
        hits.agent_max_scroll = 0;
        hits.agent_scroll_metrics = None;
        return;
    }

    let mut body = agent_area;
    if let Some(badge) = format_rail_blocked_badge(blocked) {
        put_text(
            buffer,
            body.x,
            body.y,
            body.width,
            &badge,
            Style::default()
                .fg(palette.red)
                .add_modifier(Modifier::BOLD),
        );
        body.y = body.y.saturating_add(1);
        body.height = body.height.saturating_sub(1);
    }

    if config.mouse_capture {
        hits.agent_body = body;
    }
    if body.is_empty() {
        *state.reveal_focused_agent = false;
        hits.agent_max_scroll = 0;
        hits.agent_scroll_metrics = None;
        return;
    }

    let row_heights = vec![1u16; items.len()];
    let gaps = vec![0u16; items.len()];
    if std::mem::take(state.reveal_focused_agent)
        && let Some(target) = state
            .active_worker_popup
            .and_then(|worker| items.iter().position(|item| item.is_pane(worker)))
            .or_else(|| {
                items
                    .iter()
                    .position(RailAgentItem::is_focused_agent)
                    .or_else(|| items.iter().position(RailAgentItem::encloses_focused))
            })
    {
        *state.agent_scroll = list_scroll_start_to_reveal_in_section(
            &row_heights,
            &gaps,
            body.height,
            *state.agent_scroll,
            target,
            |index| items[index].is_open_header(),
        );
    }

    let metrics = list_scroll_metrics(&row_heights, &gaps, body.height, *state.agent_scroll);
    hits.agent_max_scroll = metrics.max_offset_from_bottom;
    hits.agent_scroll_metrics = Some(metrics);
    *state.agent_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);

    let multi_endpoint = state.endpoints.len() > 1;
    let mut y = body.y;
    for item in items.into_iter().skip(*state.agent_scroll) {
        if y >= body.bottom() {
            break;
        }
        let rect = Rect::new(body.x, y, body.width, 1);
        render_rail_agent_item(buffer, rect, item, multi_endpoint, mark_style, config, hits);
        y = y.saturating_add(1);
    }
}

fn render_rail_group_header(
    buffer: &mut Buffer,
    rect: Rect,
    expanded: bool,
    chev_color: Color,
    badge: (&str, Color),
    count: usize,
    count_color: Color,
) {
    let chev = if expanded { "▾" } else { "▸" };
    let right = rect.right();
    let mut x = put_segment(
        buffer,
        rect.x,
        rect.y,
        right,
        chev,
        Style::default().fg(chev_color),
    );
    x = put_segment(
        buffer,
        x,
        rect.y,
        right,
        badge.0,
        Style::default().fg(badge.1),
    );
    put_segment(
        buffer,
        x,
        rect.y,
        right,
        &format_rail_pinned_count(count),
        Style::default().fg(count_color),
    );
}

fn render_rail_agent_item(
    buffer: &mut Buffer,
    rect: Rect,
    item: RailAgentItem,
    multi_endpoint: bool,
    mark_style: SpaceIdentityMarkStyle,
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    match item {
        RailAgentItem::CollapsedSpace {
            endpoint_id,
            workspace_id,
            workspace_label,
            contains_focused,
            stale,
        } => {
            let chev_style = if stale {
                Style::default()
                    .fg(palette.overlay0)
                    .add_modifier(Modifier::DIM)
            } else if contains_focused {
                Style::default().fg(palette.accent)
            } else {
                Style::default().fg(palette.overlay0)
            };
            put_text(buffer, rect.x, rect.y, 1, "▸", chev_style);
            if rect.width >= 2
                && let Some(mark) =
                    space_identity_mark(&workspace_label, &workspace_id, mark_style, palette)
            {
                render_space_mark_cell(
                    buffer,
                    rect.x.saturating_add(1),
                    rect.y,
                    mark,
                    mark_style,
                    stale,
                    palette,
                );
            }
            if config.mouse_capture {
                if multi_endpoint {
                    hits.extra.endpoint_agent_space_headers.push((
                        rect,
                        endpoint_id,
                        workspace_label,
                    ));
                } else {
                    hits.extra.agent_space_headers.push((rect, workspace_label));
                }
            }
        }
        RailAgentItem::Agent {
            endpoint_id,
            row,
            workspace_id,
            workspace_label,
            is_nested_helper,
            stale,
        } => {
            let connector = is_nested_helper.then_some(if *row.levels.last().unwrap_or(&false) {
                "├"
            } else {
                "└"
            });
            let bg = row.focused.then_some(palette.active_row_bg);
            render_rail_mark_row(
                buffer,
                rect,
                (&workspace_label, &workspace_id),
                connector,
                row.status,
                row.focused,
                stale,
                bg,
                mark_style,
                config.status_indicators,
                palette,
            );
            if config.mouse_capture {
                if multi_endpoint {
                    hits.endpoint_agents.push((rect, endpoint_id, row.pane_id));
                } else {
                    hits.agents.push((rect, row.pane_id));
                }
            }
        }
        RailAgentItem::HelperSummary {
            endpoint_id,
            parent_pane_id,
            hidden_count,
            stale,
        } => {
            let mut style = Style::default().fg(palette.overlay0);
            if stale {
                style = style.add_modifier(Modifier::DIM);
            }
            put_text(
                buffer,
                rect.x,
                rect.y,
                rect.width,
                &format_rail_helper_summary(hidden_count),
                style,
            );
            if config.mouse_capture {
                hits.extra
                    .agent_helper_summaries
                    .push((rect, endpoint_id, parent_pane_id));
            }
        }
        RailAgentItem::PinnedHeader {
            count,
            expanded,
            contains_focused,
        } => {
            render_rail_group_header(
                buffer,
                rect,
                expanded,
                if !expanded && contains_focused {
                    palette.accent
                } else {
                    palette.overlay1
                },
                ("*", palette.yellow),
                count,
                palette.overlay0,
            );
            if config.mouse_capture {
                hits.extra.agent_pinned_header = Some(rect);
            }
        }
        RailAgentItem::IdleHeader {
            count,
            expanded,
            contains_focused,
        } => {
            render_rail_group_header(
                buffer,
                rect,
                expanded,
                if !expanded && contains_focused {
                    palette.accent
                } else {
                    palette.overlay0
                },
                (
                    status_icon(AgentStatus::Idle, config.status_indicators),
                    status_color(AgentStatus::Idle, palette),
                ),
                count,
                palette.overlay0,
            );
            if config.mouse_capture {
                hits.extra.agent_idle_header = Some(rect);
            }
        }
    }
}
