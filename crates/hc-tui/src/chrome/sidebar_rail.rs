use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use crate::config::{SpaceIdentityMarkStyle, StatusIndicatorStyle};

use super::palette::Palette;
use super::render::{
    ShellHitMap, ShellRenderState, put_right_text, put_text, render_sidebar_background,
};
use super::sidebar_compact::{apply_square_bg_except, apply_stale_style_except};
use super::sidebar_rail_agents::render_rail_agents;
use super::sidebar_rail_entries::rail_mark_style;
use super::sidebar_rail_spaces::render_rail_spaces;
use super::snapshot::ClientShellSnapshot;
use super::space_marks::{render_space_mark_cell, space_identity_mark};
use super::spans::sidebar_section_heights;
use super::status::{AgentStatus, status_color, status_icon};

struct RailLayout {
    content: Rect,
    center_x: u16,
    top_rule_y: Option<u16>,
    workspace_area: Rect,
    section_rule_y: Option<u16>,
    agent_area: Rect,
    footer_rule_y: Option<u16>,
    footer_y: Option<u16>,
}

fn rail_layout(area: Rect, split: f32) -> RailLayout {
    let content = Rect::new(area.x, area.y, area.width.saturating_sub(1), area.height);
    let center_x = content.x + content.width.min(4) / 2;
    let top_rows = if content.height >= 5 {
        3
    } else if content.height >= 2 {
        2
    } else {
        content.height
    };
    let bottom_rows = if content.height >= 6 {
        2
    } else if content.height >= 3 {
        1
    } else {
        0
    };
    let middle = Rect::new(
        content.x,
        content.y.saturating_add(top_rows),
        content.width,
        content
            .height
            .saturating_sub(top_rows.saturating_add(bottom_rows)),
    );
    let (workspace_area, section_rule_y, agent_area) = if middle.height >= 4 {
        let (ws_h, detail_h) = sidebar_section_heights(middle.height, split);
        let ws = Rect::new(middle.x, middle.y, middle.width, ws_h);
        let rule_y = (detail_h > 0).then_some(middle.y.saturating_add(ws_h));
        let agent = Rect::new(
            middle.x,
            middle.y.saturating_add(ws_h).saturating_add(1),
            middle.width,
            detail_h.saturating_sub(1),
        );
        (ws, rule_y, agent)
    } else {
        (middle, None, Rect::default())
    };
    RailLayout {
        content,
        center_x,
        top_rule_y: (content.height >= 5).then_some(content.y.saturating_add(2)),
        workspace_area,
        section_rule_y,
        agent_area,
        footer_rule_y: (content.height >= 6).then_some(content.bottom().saturating_sub(2)),
        footer_y: (content.height >= 3).then_some(content.bottom().saturating_sub(1)),
    }
}

fn draw_hairline(buffer: &mut Buffer, area: Rect, y: Option<u16>, palette: &Palette) {
    let Some(y) = y else {
        return;
    };
    if area.width == 0 {
        return;
    }
    put_text(
        buffer,
        area.x,
        y,
        area.width,
        &"─".repeat(area.width as usize),
        Style::default().fg(palette.surface_dim),
    );
}

/// Render the 5-column folded sidebar rail for both single- and multi-endpoint sessions.
pub(super) fn render_rail(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &super::ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    if area.width == 0 || area.height == 0 {
        *state.reveal_navigation_workspace = false;
        *state.reveal_focused_workspace = false;
        *state.reveal_focused_agent = false;
        return;
    }

    let palette = &config.palette;
    render_sidebar_background(buffer, area, palette);
    let layout = rail_layout(area, state.sidebar_section_split);
    hits.sidebar_divider = Rect::default();
    hits.sidebar_section_divider = Rect::default();
    if layout.content.is_empty() {
        *state.reveal_navigation_workspace = false;
        *state.reveal_focused_workspace = false;
        *state.reveal_focused_agent = false;
        return;
    }

    let content = layout.content;
    let toggle_style = if content.height < 3 {
        state.update_badge.accent_style(palette)
    } else {
        None
    }
    .unwrap_or_else(|| Style::default().fg(palette.overlay0));
    put_text(buffer, layout.center_x, content.y, 1, "»", toggle_style);
    hits.sidebar_toggle = Rect::new(content.x, content.y, content.width, 1);

    if content.height >= 2 {
        let search_y = content.y.saturating_add(1);
        put_text(
            buffer,
            layout.center_x,
            search_y,
            1,
            "/",
            Style::default().fg(palette.overlay0),
        );
        if config.mouse_capture {
            hits.extra.sidebar_search = Some(Rect::new(content.x, search_y, content.width, 1));
        }
    }

    draw_hairline(buffer, content, layout.top_rule_y, palette);
    draw_hairline(buffer, content, layout.section_rule_y, palette);
    draw_hairline(buffer, content, layout.footer_rule_y, palette);

    if let Some(footer_y) = layout.footer_y {
        let launcher_style = state
            .update_badge
            .accent_style(palette)
            .unwrap_or_else(|| Style::default().fg(palette.overlay0));
        put_text(buffer, layout.center_x, footer_y, 1, "≡", launcher_style);
        if config.mouse_capture {
            hits.global_launcher = Rect::new(content.x, footer_y, content.width, 1);
        }
    }

    let mark_style = rail_mark_style(config.space_identity_marks);
    render_rail_spaces(
        buffer,
        layout.workspace_area,
        layout.center_x,
        snapshot,
        config,
        state,
        mark_style,
        hits,
    );
    render_rail_agents(
        buffer,
        layout.agent_area,
        snapshot,
        config,
        state,
        mark_style,
        hits,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_rail_mark_row(
    buffer: &mut Buffer,
    rect: Rect,
    space: (&str, &str),
    tree_connector: Option<&str>,
    status: AgentStatus,
    focused: bool,
    stale: bool,
    bg: Option<Color>,
    mark_style: SpaceIdentityMarkStyle,
    indicators: StatusIndicatorStyle,
    palette: &Palette,
) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    let status_glyph = status_icon(status, indicators);
    let status_style = Style::default().fg(status_color(status, palette));
    let mut letter_cell = None;

    if rect.width == 1 {
        put_text(buffer, rect.x, rect.y, 1, status_glyph, status_style);
    } else {
        let mark_x = if rect.width >= 4 {
            rect.x.saturating_add(1)
        } else {
            rect.x
        };
        if rect.width >= 4 && focused {
            put_text(
                buffer,
                rect.x,
                rect.y,
                1,
                "\u{258f}",
                Style::default().fg(palette.accent),
            );
        }
        if let Some(connector) = tree_connector {
            put_text(
                buffer,
                mark_x,
                rect.y,
                1,
                connector,
                Style::default().fg(palette.overlay0),
            );
        } else if let Some(mark) = space_identity_mark(space.0, space.1, mark_style, palette) {
            render_space_mark_cell(buffer, mark_x, rect.y, mark, mark_style, stale, palette);
            if mark_style == SpaceIdentityMarkStyle::Letter {
                letter_cell = Some((mark_x, rect.y));
            }
        }
        put_right_text(buffer, rect, rect.y, status_glyph, status_style);
    }

    if stale {
        apply_stale_style_except(buffer, rect, palette, letter_cell);
    }
    apply_square_bg_except(buffer, rect, bg, letter_cell);
}
