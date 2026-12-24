//! Compact single-line workspace row renderer.

use std::collections::HashSet;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};

use super::palette::Palette;
use super::render::{put_segment, put_text};
use super::sidebar_compact::{
    apply_square_bg, apply_square_bg_except, apply_stale_style_except, compact_helper_toggle_rect,
};
use super::sidebar_render::parent_group_key;
use super::snapshot::{ClientShellSnapshot, ClientShellWorkspace};
use super::space_marks::{render_space_mark_cell, space_identity_mark};
use super::status::{AgentStatus, status_color, status_icon};
use super::text::{display_width, truncate_end};
use super::workspace::{
    WorkspaceEntry, workspace_active_background, workspace_selection_background,
};
use crate::config::{SpaceIdentityMarkStyle, StatusIndicatorStyle};

/// Compact workspace flags bundled for single-line rendering.
pub(super) struct CompactWorkspaceFlags {
    pub status: AgentStatus,
    pub focused: bool,
    pub selected: bool,
    pub navigating: bool,
    pub dragged: bool,
    pub stale: bool,
}

/// Render a 1-row compact workspace entry and return its `group_toggle` hit if shown.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_compact_workspace_row(
    buffer: &mut Buffer,
    hit_rect: Rect,
    draw_rect: Rect,
    snapshot: &ClientShellSnapshot,
    entry: &WorkspaceEntry,
    workspace: &ClientShellWorkspace,
    flags: CompactWorkspaceFlags,
    indicators: StatusIndicatorStyle,
    mark_style: SpaceIdentityMarkStyle,
    collapsed_groups: &HashSet<String>,
    palette: &Palette,
) -> Option<(Rect, String)> {
    if hit_rect.is_empty() {
        return None;
    }

    let background = if flags.selected {
        Some(workspace_selection_background(palette))
    } else if flags.dragged {
        Some(palette.surface1)
    } else if flags.focused {
        Some(workspace_active_background(palette, flags.navigating))
    } else {
        None
    };

    if draw_rect.is_empty() {
        apply_square_bg(buffer, hit_rect, background);
        return None;
    }

    let icon = status_icon(flags.status, indicators);
    let icon_w = display_width(icon) as u16;
    if draw_rect.width < icon_w {
        apply_square_bg(buffer, hit_rect, background);
        return None;
    }

    let dot_x = draw_rect.right().saturating_sub(icon_w);
    put_text(
        buffer,
        dot_x,
        draw_rect.y,
        icon_w,
        icon,
        Style::default().fg(status_color(flags.status, palette)),
    );

    let group_key = parent_group_key(snapshot, entry.index);
    let toggle = group_key
        .as_ref()
        .and_then(|_| compact_helper_toggle_rect(draw_rect, icon_w));
    let group_toggle = if let (Some(toggle_rect), Some(key)) = (toggle, group_key) {
        put_text(
            buffer,
            toggle_rect.x,
            toggle_rect.y,
            1,
            if collapsed_groups.contains(&key) {
                "▸"
            } else {
                "▾"
            },
            Style::default().fg(palette.accent),
        );
        Some((toggle_rect, key))
    } else {
        None
    };

    let content_right = toggle.map_or(dot_x, |rect| rect.x).saturating_sub(1);
    let mut text_x = put_segment(
        buffer,
        draw_rect.x,
        draw_rect.y,
        content_right,
        " ",
        Style::default(),
    );
    if entry.indented {
        let prefix = if entry.last_child { "└ " } else { "├ " };
        text_x = put_segment(
            buffer,
            text_x,
            draw_rect.y,
            content_right,
            prefix,
            Style::default().fg(palette.overlay0),
        );
    }
    let mark = (!entry.indented && content_right.saturating_sub(text_x) >= 3)
        .then(|| {
            space_identity_mark(
                &workspace.label,
                &workspace.workspace_id,
                mark_style,
                palette,
            )
        })
        .flatten();
    let mut letter_cell = None;
    if let Some(mark) = mark {
        let mark_x = text_x;
        render_space_mark_cell(
            buffer,
            mark_x,
            draw_rect.y,
            mark,
            mark_style,
            flags.stale,
            palette,
        );
        put_segment(
            buffer,
            mark_x.saturating_add(1),
            draw_rect.y,
            content_right,
            " ",
            Style::default(),
        );
        if mark_style == SpaceIdentityMarkStyle::Letter {
            letter_cell = Some((mark_x, draw_rect.y));
        }
        text_x = mark_x.saturating_add(2);
    }

    let auto_linked = entry.indented && !workspace.custom_label;
    let label = if auto_linked {
        workspace
            .branch
            .as_deref()
            .map(str::trim)
            .map(|branch| branch.strip_prefix("worktree/").unwrap_or(branch))
            .filter(|branch| !branch.is_empty())
            .unwrap_or(&workspace.label)
    } else {
        &workspace.label
    };
    let branch = (!auto_linked)
        .then(|| {
            workspace
                .branch
                .as_deref()
                .map(str::trim)
                .filter(|b| !b.is_empty())
        })
        .flatten();

    let highlighted = flags.focused || flags.dragged;
    let label_style = Style::default()
        .fg(if highlighted {
            palette.text
        } else {
            palette.subtext0
        })
        .add_modifier(if highlighted {
            Modifier::BOLD
        } else {
            Modifier::empty()
        });
    let branch_style = Style::default().fg(palette.overlay0);

    let avail = content_right.saturating_sub(text_x) as usize;
    if avail > 0 {
        if let Some(branch_name) = branch
            && avail >= 9
        {
            let label_w = display_width(label);
            let branch_w = display_width(branch_name);
            let label_budget = avail
                .saturating_sub(1 + branch_w)
                .max(6.min(label_w))
                .min(avail.saturating_sub(3));
            let shown_label = truncate_end(label, label_budget);
            let shown_label_w = display_width(&shown_label);
            let branch_budget = avail.saturating_sub(shown_label_w + 1);
            let shown_branch = truncate_end(branch_name, branch_budget);
            let shown_branch_w = display_width(&shown_branch) as u16;

            put_segment(
                buffer,
                text_x,
                draw_rect.y,
                content_right,
                &shown_label,
                label_style,
            );
            if shown_branch_w >= 2 {
                put_text(
                    buffer,
                    content_right.saturating_sub(shown_branch_w),
                    draw_rect.y,
                    shown_branch_w,
                    &shown_branch,
                    branch_style,
                );
            }
        } else {
            let shown_label = truncate_end(label, avail);
            put_segment(
                buffer,
                text_x,
                draw_rect.y,
                content_right,
                &shown_label,
                label_style,
            );
        }
    }

    if flags.stale {
        apply_stale_style_except(buffer, hit_rect, palette, letter_cell);
    }
    apply_square_bg_except(buffer, hit_rect, background, letter_cell);
    group_toggle
}
