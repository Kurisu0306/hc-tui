//! hc-tui only: the machines popup — every machine on one row with its
//! live state at the right, in a centred modal.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use super::endpoints::endpoint_badge;
use super::palette::Palette;
use super::popup_frame::{PopupChrome, contrast, open_centered, overlay_bg};
use super::render::{display_width, put_right_text, put_text};
use super::snapshot::{ClientEndpointId, ClientShellEndpoint};

const TITLE: &str = "machines";
/// `n` on a row: the machine menu's New workspace. The hint for a machine
/// that takes one, where Enter does nothing (`Local`, an online machine).
const NEW_WORKSPACE_HINT: &str = "n workspace · esc close";
/// The hint for an offline machine, where `n` does nothing and Enter is
/// the way in.
const CONNECT_HINT: &str = "enter connect · esc close";
const LOGIN_HINT: &str = "enter log in · esc close";
/// The hint when neither `n` nor Enter does anything (the core link is
/// down).
const CLOSE_HINT: &str = "esc close";
const WIDTH: u16 = 40;
/// The title, the blank row above the hint and the hint.
const FIXED_ROWS: u16 = 3;

/// Row hit areas of the open popup, filled while drawing.
pub(crate) type MachineRows = Vec<(Rect, ClientEndpointId)>;

/// What Enter does on the highlighted machine; the hint says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnterAction {
    Nothing,
    Connect,
    LogIn,
}

/// Draws the popup over `buffer`. A list taller than the screen scrolls
/// just far enough to keep `selected` visible.
pub(crate) fn render(
    buffer: &mut Buffer,
    endpoints: &[ClientShellEndpoint],
    selected: &ClientEndpointId,
    enter: EnterAction,
    can_new_workspace: bool,
    palette: &Palette,
    shadow: bool,
) -> (MachineRows, Rect) {
    let count = u16::try_from(endpoints.len()).unwrap_or(u16::MAX);
    let Some(geometry) = open_centered(
        buffer,
        buffer.area,
        WIDTH,
        count.saturating_add(FIXED_ROWS),
        20,
        3,
        palette.accent,
        PopupChrome::Standard,
        palette,
        shadow,
    ) else {
        return (Vec::new(), Rect::default());
    };
    let inner = geometry.inner;
    let base = Style::default().fg(palette.text).bg(overlay_bg(palette));
    // A screen too short for the title and hint keeps the rows.
    let framed = inner.height > FIXED_ROWS;
    let list = if framed {
        Rect::new(inner.x, inner.y + 1, inner.width, inner.height - FIXED_ROWS)
    } else {
        inner
    };
    let position = endpoints
        .iter()
        .position(|endpoint| &endpoint.endpoint_id == selected)
        .unwrap_or(0);
    if framed {
        // `n` is only advertised on a machine that can take a new
        // workspace; on an offline machine Enter is the way in, and with
        // the core link down neither does anything.
        let hint = match enter {
            EnterAction::LogIn => LOGIN_HINT,
            EnterAction::Connect => CONNECT_HINT,
            EnterAction::Nothing if can_new_workspace => NEW_WORKSPACE_HINT,
            EnterAction::Nothing => CLOSE_HINT,
        };
        put_text(
            buffer,
            inner.x,
            inner.y,
            inner.width,
            TITLE,
            base.add_modifier(Modifier::BOLD),
        );
        put_text(
            buffer,
            inner.x,
            inner.bottom() - 1,
            inner.width,
            hint,
            base.fg(palette.overlay0),
        );
    }
    let first = (position + 1).saturating_sub(usize::from(list.height));
    let rows = endpoints
        .iter()
        .skip(first)
        .zip(list.y..list.bottom())
        .map(|(endpoint, y)| {
            let row = Rect::new(list.x, y, list.width, 1);
            let highlighted = &endpoint.endpoint_id == selected;
            render_row(buffer, row, endpoint, highlighted, palette);
            (row, endpoint.endpoint_id.clone())
        })
        .collect();
    (rows, geometry.outer)
}

fn render_row(
    buffer: &mut Buffer,
    row: Rect,
    endpoint: &ClientShellEndpoint,
    highlighted: bool,
    palette: &Palette,
) {
    let (glyph, word, color) = endpoint_badge(endpoint, palette);
    let badge = format!("{glyph} {word} ");
    let (label_style, badge_style) = if highlighted {
        let style = Style::default()
            .fg(contrast(palette))
            .bg(palette.accent)
            .add_modifier(Modifier::BOLD);
        (style, style)
    } else {
        let style = Style::default().fg(palette.text).bg(overlay_bg(palette));
        (style, style.fg(color))
    };
    buffer.set_style(row, label_style);
    put_text(
        buffer,
        row.x,
        row.y,
        row.width
            .saturating_sub(display_width(&badge).saturating_add(1)),
        &format!(" {}", endpoint.label),
        label_style,
    );
    put_right_text(buffer, row, row.y, &badge, badge_style);
}
