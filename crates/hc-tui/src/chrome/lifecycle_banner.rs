// Derived from herdr src/client/shell/endpoint_notices.rs (Apache-2.0).
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::endpoints::endpoint_status_presentation;
use super::palette::Palette;
use super::render::{display_width, put_text};
use super::snapshot::ClientEndpointStatus;

/// `<glyph> <label> · <state word>` flush top right of `area`, `top_offset`
/// rows down, on surface0 in the state colour. Returns the painted rect —
/// empty while the endpoint is Online, when nothing is drawn.
pub(crate) fn render_lifecycle_banner(
    buffer: &mut Buffer,
    area: Rect,
    label: &str,
    status: ClientEndpointStatus,
    top_offset: u16,
    palette: &Palette,
) -> Rect {
    if area.is_empty() || status == ClientEndpointStatus::Online {
        return Rect::default();
    }
    let (symbol, state, color) = endpoint_status_presentation(status, palette);
    let text = format!("{symbol} {label} · {state}");
    let width = display_width(&text).saturating_add(2).min(area.width);
    let y = area
        .y
        .saturating_add(top_offset)
        .min(area.bottom().saturating_sub(1));
    let rect = Rect::new(area.right().saturating_sub(width), y, width, 1);
    super::wide::clear_overlay(buffer, rect);
    buffer.set_style(rect, Style::default().bg(palette.surface0));
    put_text(
        buffer,
        rect.x.saturating_add(1),
        rect.y,
        rect.width.saturating_sub(2),
        &text,
        Style::default().fg(color).bg(palette.surface0),
    );
    rect
}
