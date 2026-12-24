//! Compact sidebar chrome headers, search bar, bottom footer, and agents heading.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::agent_rows::{PanelRow, render_section_header, render_space_header};
use super::render::{ShellHitMap, ShellRenderState, display_width, put_segment, put_text};
use super::status::{AgentStatus, status_color};
use super::text::truncate_end;

/// Render the top-right `«` sidebar collapse toggle when a top bar or spaces
/// section row exists, leaving footer-only heights untouched.
pub(super) fn render_compact_sidebar_toggle(
    buffer: &mut Buffer,
    area: Rect,
    geom: &super::sidebar_compact::CompactSidebarGeometry,
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) -> Rect {
    if geom.top_bar.is_none() && geom.workspace_area.is_empty() {
        hits.sidebar_toggle = Rect::default();
        return hits.sidebar_toggle;
    }
    hits.sidebar_toggle = Rect::new(
        area.right().saturating_sub(2),
        area.y,
        u16::from(area.width > 1),
        u16::from(area.height > 0),
    );
    if !hits.sidebar_toggle.is_empty() {
        put_text(
            buffer,
            hits.sidebar_toggle.x,
            hits.sidebar_toggle.y,
            hits.sidebar_toggle.width,
            "«",
            Style::default().fg(config.palette.overlay0),
        );
    }
    hits.sidebar_toggle
}

/// Render the compact 1-row search/jump bar when enabled and space permits.
pub(super) fn render_compact_top_search_bar(
    buffer: &mut Buffer,
    top_bar: Option<Rect>,
    has_toggle: bool,
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    let Some(bar) = top_bar.filter(|rect| !rect.is_empty()) else {
        hits.extra.sidebar_search = None;
        return;
    };
    let search_w = if has_toggle {
        bar.width.saturating_sub(1)
    } else {
        bar.width
    };
    if search_w == 0 {
        hits.extra.sidebar_search = None;
        return;
    }
    let search_rect = Rect::new(bar.x, bar.y, search_w, 1);
    hits.extra.sidebar_search = if config.mouse_capture {
        Some(search_rect)
    } else {
        None
    };

    let muted = Style::default().fg(config.palette.overlay0);
    let cue = " / Search";
    let cue_w = display_width(cue);
    let hint = config
        .keybinds
        .keybinds
        .goto
        .bindings
        .first()
        .map(|binding| binding.label.as_str())
        .filter(|label| !label.is_empty());

    let right_gap = u16::from(has_toggle);
    if let Some(hint_label) = hint {
        let hint_w = display_width(hint_label);
        if search_rect.width >= cue_w.saturating_add(1 + hint_w + right_gap) {
            put_text(buffer, search_rect.x, search_rect.y, cue_w, cue, muted);
            let hint_x = search_rect.right().saturating_sub(hint_w + right_gap);
            put_text(buffer, hint_x, search_rect.y, hint_w, hint_label, muted);
            return;
        }
    }

    let shown = truncate_end(cue, search_rect.width as usize);
    put_text(
        buffer,
        search_rect.x,
        search_rect.y,
        search_rect.width,
        &shown,
        muted,
    );
}

/// Render the `" spaces"` / `" machines"` heading with compact `+` (and optional `«`).
pub(super) fn render_compact_spaces_heading(
    buffer: &mut Buffer,
    workspace_area: Rect,
    title: &str,
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    hits.update_badge = Rect::default();
    if workspace_area.is_empty() {
        hits.new_workspace = Rect::default();
        return;
    }

    let has_toggle = !config.compact_search_bar_enabled();
    let palette = &config.palette;
    let mut title_right = if has_toggle {
        workspace_area.right().saturating_sub(1)
    } else {
        workspace_area.right()
    };

    if config.mouse_capture {
        let min_width = if has_toggle { 4 } else { 3 };
        if workspace_area.width >= min_width {
            let plus_x = if has_toggle {
                workspace_area.right().saturating_sub(3)
            } else {
                workspace_area.right().saturating_sub(1)
            };
            put_text(
                buffer,
                plus_x,
                workspace_area.y,
                1,
                "+",
                Style::default().fg(palette.overlay0),
            );
            hits.new_workspace = Rect::new(plus_x, workspace_area.y, 1, 1);
            title_right = plus_x.saturating_sub(1);
        } else {
            hits.new_workspace = Rect::default();
        }
    } else {
        hits.new_workspace = Rect::default();
    }

    let title_width = title_right.saturating_sub(workspace_area.x);
    let shown = truncate_end(title, title_width as usize);
    put_text(
        buffer,
        workspace_area.x,
        workspace_area.y,
        title_width,
        &shown,
        Style::default()
            .fg(palette.overlay0)
            .add_modifier(Modifier::BOLD),
    );
}

/// Render the dedicated 1-row bottom compact sidebar footer.
pub(super) fn render_compact_footer(
    buffer: &mut Buffer,
    footer: Option<Rect>,
    state: &ShellRenderState<'_>,
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    let Some(footer) = footer.filter(|rect| !rect.is_empty()) else {
        hits.global_launcher = Rect::default();
        return;
    };

    let palette = &config.palette;
    let label = if state.endpoints.len() > 1 {
        format!(
            " {}",
            super::endpoint_sidebar_row::active_endpoint_label(state)
        )
    } else {
        " Local".to_owned()
    };

    if config.mouse_capture {
        let dot = state.update_badge.accent_style(palette);
        let menu_w = 4u16;
        let dot_w = if dot.is_some() { 2u16 } else { 0u16 };
        let full_w = dot_w + menu_w;
        if footer.width >= full_w {
            hits.global_launcher = Rect::new(footer.right() - full_w, footer.y, full_w, 1);
            if let Some(style) = dot {
                put_text(buffer, footer.right() - full_w, footer.y, 2, "● ", style);
            }
            put_text(
                buffer,
                footer.right() - menu_w,
                footer.y,
                menu_w,
                "menu",
                Style::default().fg(palette.overlay0),
            );
        } else if footer.width >= menu_w {
            hits.global_launcher = Rect::new(footer.right() - menu_w, footer.y, menu_w, 1);
            put_text(
                buffer,
                footer.right() - menu_w,
                footer.y,
                menu_w,
                "menu",
                Style::default().fg(palette.overlay0),
            );
        } else {
            hits.global_launcher = Rect::default();
        }
    } else {
        hits.global_launcher = Rect::default();
    }

    let left_max = if hits.global_launcher.is_empty() {
        footer.width
    } else {
        footer
            .width
            .saturating_sub(hits.global_launcher.width.saturating_add(1))
    };
    let shown = truncate_end(&label, left_max as usize);
    put_text(
        buffer,
        footer.x,
        footer.y,
        left_max,
        &shown,
        Style::default().fg(palette.overlay0),
    );
}

/// Render the 2-row compact agents heading (`───` divider + ` agents N` + `M blocked`).
pub(super) fn render_compact_agent_panel_header(
    buffer: &mut Buffer,
    area: Rect,
    agent_view_label: Option<&str>,
    (total, blocked): (usize, usize),
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) -> bool {
    if area.height == 0 {
        hits.agent_sort_toggle = Rect::default();
        return false;
    }
    let palette = &config.palette;
    put_text(
        buffer,
        area.x,
        area.y,
        area.width,
        &"─".repeat(area.width as usize),
        Style::default().fg(palette.surface_dim),
    );
    if area.height < 2 {
        hits.agent_sort_toggle = Rect::default();
        return false;
    }

    let y = area.y + 1;
    let title_text = agent_view_label
        .map(|label| format!(" {label}"))
        .unwrap_or_else(|| " agents".to_owned());
    let count_text = format!(" {total}");
    let full_left_w = display_width(&title_text).saturating_add(display_width(&count_text));

    let blocked_text = (blocked > 0).then(|| format!("{blocked} blocked"));
    let blocked_w = blocked_text.as_deref().map_or(0, display_width);
    let show_blocked = blocked_text
        .as_ref()
        .is_some_and(|_| area.width >= full_left_w.saturating_add(1 + blocked_w));

    let left_limit = if show_blocked {
        area.right().saturating_sub(blocked_w + 1)
    } else {
        area.right()
    };

    let title_style = Style::default()
        .fg(if agent_view_label.is_some() {
            palette.accent
        } else {
            palette.overlay0
        })
        .add_modifier(Modifier::BOLD);
    let count_style = Style::default().fg(palette.overlay0);

    let after_title = put_segment(buffer, area.x, y, left_limit, &title_text, title_style);
    let after_count = put_segment(buffer, after_title, y, left_limit, &count_text, count_style);

    if show_blocked && let Some(badge) = blocked_text {
        put_text(
            buffer,
            area.right().saturating_sub(blocked_w),
            y,
            blocked_w,
            &badge,
            Style::default().fg(status_color(AgentStatus::Blocked, palette)),
        );
    }

    let toggle_width = after_count.saturating_sub(area.x);
    hits.agent_sort_toggle =
        if config.mouse_capture && agent_view_label.is_none() && toggle_width > 0 {
            Rect::new(area.x, y, toggle_width, 1)
        } else {
            Rect::default()
        };

    true
}

/// Render non-agent agent-panel chrome rows shared across baseline and compact sidebars.
pub(super) fn render_panel_row_chrome(
    buffer: &mut Buffer,
    rect: Rect,
    row: &PanelRow,
    config: &super::ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    match row {
        PanelRow::Space(header) => {
            if let Some(control) = render_space_header(
                buffer,
                rect,
                &header.label,
                header.collapsed.then_some(header.agents),
                config,
            ) {
                hits.extra
                    .agent_space_headers
                    .push((control, header.space.clone()));
            }
        }
        PanelRow::HelperSummary {
            endpoint_id,
            parent_pane_id,
            hidden_count,
            levels,
        } => {
            super::agent_rows::render_helper_summary(buffer, rect, *hidden_count, levels, config);
            if config.mouse_capture {
                hits.extra.agent_helper_summaries.push((
                    rect,
                    endpoint_id.clone(),
                    parent_pane_id.clone(),
                ));
            }
        }
        PanelRow::PinnedHeader {
            count, expanded, ..
        } => {
            hits.extra.agent_pinned_header =
                render_section_header(buffer, rect, "pinned", *count, *expanded, config);
        }
        PanelRow::IdleHeader {
            count, expanded, ..
        } => {
            hits.extra.agent_idle_header =
                render_section_header(buffer, rect, "idle", *count, *expanded, config);
        }
        PanelRow::Agent(_) => {}
    }
}
