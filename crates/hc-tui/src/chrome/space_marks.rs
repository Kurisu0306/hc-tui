//! Deterministic, theme-derived space identity marks for compact sidebar and rail surfaces.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};
use unicode_width::UnicodeWidthChar;

use super::palette::Palette;
use crate::config::SpaceIdentityMarkStyle;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Visual space identity mark rendered in the leading column of a space or agent row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpaceMark {
    pub glyph: char,
    pub color: Color,
}

fn fnv1a_64(bytes: &[u8], lowercase_ascii: bool) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &byte in bytes {
        let normalized = if lowercase_ascii {
            byte.to_ascii_lowercase()
        } else {
            byte
        };
        hash ^= u64::from(normalized);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Choose a deterministic non-red accent color for a workspace from the active theme palette.
pub(crate) fn space_mark_color(label: &str, workspace_id: &str, palette: &Palette) -> Color {
    let trimmed = label.trim();
    let hash = if trimmed.is_empty() {
        fnv1a_64(workspace_id.as_bytes(), false)
    } else {
        fnv1a_64(trimmed.as_bytes(), true)
    };
    let pool = [
        palette.teal,
        palette.blue,
        palette.mauve,
        palette.peach,
        palette.green,
        palette.yellow,
    ];
    pool[(hash % pool.len() as u64) as usize]
}

/// Extract a guaranteed 1-cell uppercase alphanumeric glyph for a workspace label, or `'?'`.
pub(crate) fn space_mark_letter(label: &str) -> char {
    let Some(first) = label.trim().chars().find(|ch| ch.is_alphanumeric()) else {
        return '?';
    };
    if first.is_ascii() {
        return first.to_ascii_uppercase();
    }
    let mut upper = first.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(single), None) if UnicodeWidthChar::width(single) == Some(1) => single,
        _ => '?',
    }
}

/// Resolve the space identity mark for `(label, workspace_id)` under `style`, or `None` when disabled.
pub(crate) fn space_identity_mark(
    label: &str,
    workspace_id: &str,
    style: SpaceIdentityMarkStyle,
    palette: &Palette,
) -> Option<SpaceMark> {
    let glyph = match style {
        SpaceIdentityMarkStyle::None => return None,
        SpaceIdentityMarkStyle::Color => '\u{25aa}',
        SpaceIdentityMarkStyle::Letter => space_mark_letter(label),
    };
    Some(SpaceMark {
        glyph,
        color: space_mark_color(label, workspace_id, palette),
    })
}

/// Paint one 1-cell space identity mark into `buffer` if `(x, y)` lies inside `buffer.area`.
pub(crate) fn render_space_mark_cell(
    buffer: &mut Buffer,
    x: u16,
    y: u16,
    mark: SpaceMark,
    style: SpaceIdentityMarkStyle,
    stale: bool,
    palette: &Palette,
) {
    let area = buffer.area;
    if x < area.x || x >= area.right() || y < area.y || y >= area.bottom() {
        return;
    }
    match style {
        SpaceIdentityMarkStyle::None => {}
        SpaceIdentityMarkStyle::Color => {
            let cell_style = if stale {
                Style::default()
                    .fg(palette.overlay0)
                    .add_modifier(Modifier::DIM)
            } else {
                Style::default().fg(mark.color)
            };
            let cell = &mut buffer[(x, y)];
            cell.set_char(mark.glyph);
            cell.set_style(cell_style);
        }
        SpaceIdentityMarkStyle::Letter => {
            let cell_style = if stale {
                if palette.overlay0 != Color::Reset
                    && palette.panel_bg != Color::Reset
                    && palette.panel_bg != palette.overlay0
                {
                    Style::default()
                        .fg(palette.panel_bg)
                        .bg(palette.overlay0)
                        .add_modifier(Modifier::BOLD | Modifier::DIM)
                } else {
                    Style::default()
                        .fg(palette.overlay0)
                        .bg(Color::Reset)
                        .add_modifier(Modifier::BOLD | Modifier::REVERSED | Modifier::DIM)
                }
            } else if mark.color != Color::Reset
                && palette.panel_bg != Color::Reset
                && palette.panel_bg != mark.color
            {
                Style::default()
                    .fg(palette.panel_bg)
                    .bg(mark.color)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(mark.color)
                    .bg(Color::Reset)
                    .add_modifier(Modifier::BOLD | Modifier::REVERSED)
            };
            let cell = &mut buffer[(x, y)];
            cell.reset();
            cell.set_char(mark.glyph);
            cell.set_style(cell_style);
        }
    }
}
