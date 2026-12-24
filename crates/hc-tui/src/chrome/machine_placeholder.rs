// Derived from herdr src/client/shell/composition.rs (Apache-2.0).
use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::endpoints::endpoint_status_presentation;
use super::palette::Palette;
use super::render::put_text;
use super::snapshot::ClientEndpointStatus;

/// Grey `<label>: <state word>. Select a connected machine.` at the top left
/// of `area`, clipped to its width. The state word is the endpoint's own
/// (`endpoint_status_presentation`). Returns the painted rect.
pub(crate) fn render_machine_placeholder(
    buffer: &mut Buffer,
    area: Rect,
    label: &str,
    status: ClientEndpointStatus,
    palette: &Palette,
) -> Rect {
    if area.is_empty() {
        return Rect::default();
    }
    let (_, state, _) = endpoint_status_presentation(status, palette);
    let text = format!("{label}: {state}. Select a connected machine.");
    put_text(
        buffer,
        area.x,
        area.y,
        area.width,
        &text,
        Style::default().fg(palette.overlay0),
    );
    Rect::new(area.x, area.y, area.width, 1)
}
