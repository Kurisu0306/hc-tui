//! The line under a sidebar list that is longer than its panel: how many entries are out of view
//! above and below, with the mark of the most urgent of them that waits on the user.

use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use super::render::put_segment;
use super::scroll::{ScrollMetrics, list_scroll_metrics};
use super::status::{AgentStatus, status_color, status_icon, status_priority};

/// A list this short keeps every line for its entries.
const SHORT_LIST_ROWS: u16 = 4;

/// Takes the last line of `body` for the hint when the list does not fit.
pub(crate) fn reserve(body: &mut Rect, row_heights: &[u16], gaps: &[u16]) -> Option<Rect> {
    let metrics = list_scroll_metrics(row_heights, gaps, body.height, 0);
    if metrics.max_offset_from_bottom == 0 || body.height <= SHORT_LIST_ROWS {
        return None;
    }
    body.height -= 1;
    Some(Rect::new(body.x, body.bottom(), body.width, 1))
}

/// Draws the hint. `entries` holds each entry's status, `None` for one that is not counted.
pub(crate) fn render(
    buffer: &mut Buffer,
    rect: Rect,
    entries: &[Option<AgentStatus>],
    metrics: ScrollMetrics,
    config: &super::ClientShellConfig,
) {
    let start = metrics.max_offset_from_bottom - metrics.offset_from_bottom;
    let above = &entries[..start];
    let below = &entries[start + metrics.viewport_rows..];
    let sides = [("↑", above), ("↓", below)]
        .map(|(arrow, hidden)| (arrow, hidden.iter().flatten().collect::<Vec<_>>()));
    // Both counts have to fit a narrow sidebar, so the word is only there when there is room.
    let word = if sides.iter().any(|(_, hidden)| hidden.is_empty()) {
        " more"
    } else {
        ""
    };
    let mut x = rect.x.saturating_add(1);
    for (arrow, hidden) in sides.into_iter().filter(|(_, hidden)| !hidden.is_empty()) {
        let count = format!("{arrow} {}{word}", hidden.len());
        let style = Style::default().fg(config.palette.overlay0);
        x = put_segment(buffer, x, rect.y, rect.right(), &count, style);
        if let Some(status) = hidden
            .into_iter()
            .copied()
            .filter(|status| status.needs_attention())
            .max_by_key(|status| status_priority(*status))
        {
            let icon = format!(" {}", status_icon(status, config.status_indicators));
            let style = Style::default().fg(status_color(status, &config.palette));
            x = put_segment(buffer, x, rect.y, rect.right(), &icon, style);
        }
        x = x.saturating_add(2);
    }
}
