//! One row in the expanded endpoint list: the endpoint label plus its
//! status or auth signal at the right.

/// The cells a down state must leave for the row's own label:
/// the marker, one character and the gap before the badge.
const MIN_LABEL_WIDTH: u16 = 5;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use super::palette::Palette;
use super::render::{
    MachineDiagnostics, ShellRenderState, display_width, put_right_text, put_text,
};
use super::snapshot::{ClientEndpointStatus, ClientShellEndpoint};

pub(super) fn active_endpoint_label<'a>(state: &'a ShellRenderState<'_>) -> &'a str {
    state
        .endpoints
        .iter()
        .find(|endpoint| &endpoint.endpoint_id == state.active_endpoint_id)
        .map_or("Local", |endpoint| endpoint.label.as_str())
}

pub(super) fn render_endpoint_row(
    buffer: &mut Buffer,
    rect: Rect,
    marker: &str,
    endpoint: &ClientShellEndpoint,
    highlighted: bool,
    auth: &MachineDiagnostics,
    palette: &Palette,
) -> Rect {
    if highlighted {
        buffer.set_style(rect, Style::default().bg(palette.active_row_bg));
    }
    let (glyph, state, color) =
        super::endpoints::endpoint_status_presentation(endpoint.status, palette);
    let state = if endpoint.status == ClientEndpointStatus::Online {
        ""
    } else {
        state
    };
    let (badge_glyph, badge_word, badge_color) =
        super::endpoints::endpoint_badge(endpoint, palette);
    let badge = format!("{badge_glyph} {badge_word}");
    // A down state shows only where it fits beside the
    // label; without it the row keeps the reference layout.
    let detailed = endpoint.detail.is_some()
        && display_width(&badge).saturating_add(MIN_LABEL_WIDTH) <= rect.width;
    let (signal, color) = if auth.required_for(endpoint) {
        ("! auth".to_owned(), color)
    } else if detailed {
        (badge, badge_color)
    } else if endpoint.status == ClientEndpointStatus::Attention {
        ("! error".to_owned(), color)
    } else if endpoint.endpoint_id.is_local() {
        (String::new(), color)
    } else if state.is_empty() {
        (glyph.to_owned(), color)
    } else {
        (format!("{glyph} {state}"), color)
    };
    let signal_width = display_width(&signal).min(rect.width);
    put_text(
        buffer,
        rect.x,
        rect.y,
        rect.width.saturating_sub(signal_width.saturating_add(1)),
        &format!(" {marker} {}", endpoint.label),
        Style::default()
            .fg(
                if matches!(endpoint.status, ClientEndpointStatus::Disabled) {
                    palette.overlay0
                } else {
                    palette.text
                },
            )
            .add_modifier(Modifier::BOLD),
    );
    put_right_text(
        buffer,
        rect,
        rect.y,
        &signal,
        auth.badge_style(endpoint, palette, Style::default().fg(color)),
    );
    Rect::new(
        rect.right().saturating_sub(signal_width),
        rect.y,
        signal_width,
        1,
    )
}
