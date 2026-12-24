// Derived from herdr src/client/shell/endpoint_sidebar.rs (Apache-2.0).

//! The expanded machines list's footer row: `new · <machine>` at the
//! left and the `menu` launcher at the right, with the update dot.

use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::render::{ShellHitMap, ShellRenderState, display_width, put_right_text, put_text};

/// Draw the footer on the last row of `workspace_area` and record its
/// hits; nothing without mouse capture.
pub(super) fn render_machines_footer(
    buffer: &mut Buffer,
    workspace_area: Rect,
    config: &super::ClientShellConfig,
    state: &ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    let footer_y = workspace_area.bottom().saturating_sub(1);
    if config.mouse_capture {
        let label = format!(
            " new · {}",
            super::endpoint_sidebar_row::active_endpoint_label(state)
        );
        hits.new_workspace = Rect::new(
            workspace_area.x,
            footer_y,
            display_width(&label).min(workspace_area.width),
            u16::from(workspace_area.height > 0),
        );
        put_text(
            buffer,
            workspace_area.x,
            footer_y,
            workspace_area.width,
            &label,
            Style::default().fg(palette.overlay0),
        );
        let dot = state.update_badge.accent_style(palette);
        let width = if dot.is_some() { 8 } else { 6 };
        let width = width.min(workspace_area.width);
        hits.global_launcher = Rect::new(
            workspace_area.right().saturating_sub(width),
            footer_y,
            width,
            1,
        );
        put_right_text(
            buffer,
            workspace_area,
            footer_y,
            "menu",
            Style::default().fg(palette.overlay0),
        );
        if let Some(style) = dot.filter(|_| workspace_area.width >= 6) {
            put_text(
                buffer,
                workspace_area.right().saturating_sub(6),
                footer_y,
                2,
                "● ",
                style,
            );
        }
    }
}
