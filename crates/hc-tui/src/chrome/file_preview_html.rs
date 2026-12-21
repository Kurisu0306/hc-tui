//! HTML report rendering for the Quick Preview modal (Gallery caption strip +
//! image slot, plus compact metadata sub-row).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use unicode_width::UnicodeWidthStr;

use super::super::palette::Palette;
use super::super::render::put_text;
use super::body;
use super::wrap;
use super::{PreviewHtmlMode, PreviewHtmlView};

/// Renders the sub-row metadata strip for an HTML preview when search is idle.
pub(super) fn render_html_sub_row(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    html: &PreviewHtmlView<'_>,
    palette: &Palette,
    bg: Color,
) {
    let size = crate::app::file_preview_image::format_byte_size(html.file_bytes);
    let tail = match html.mode {
        PreviewHtmlMode::Gallery => {
            let idx = html.image_idx + 1;
            let count = html.image_count;
            if let Some(img) = html.active_image.as_ref() {
                format!(
                    " \u{00b7} Image {idx}/{count} \u{00b7} {} \u{00b7} {} \u{00d7} {} \u{00b7} {size}",
                    img.format_label, img.orig_width, img.orig_height
                )
            } else {
                format!(" \u{00b7} Image {idx}/{count} \u{00b7} {size}")
            }
        }
        PreviewHtmlMode::Reader => {
            if html.image_count > 0 {
                format!(
                    " \u{00b7} Reader \u{00b7} {} images \u{00b7} {size}",
                    html.image_count
                )
            } else {
                format!(" \u{00b7} Reader \u{00b7} {size}")
            }
        }
        PreviewHtmlMode::Source => format!(" \u{00b7} Source \u{00b7} {size}"),
    };
    let prefix = "HTML \u{00b7} ";
    let used = UnicodeWidthStr::width(prefix) + UnicodeWidthStr::width(tail.as_str());
    let title_budget = usize::from(width).saturating_sub(used);
    let meta = if title_budget >= 4 && !html.title.is_empty() {
        let title = truncate_right(html.title, title_budget);
        format!("{prefix}{title}{tail}")
    } else {
        format!("HTML{tail}")
    };
    put_text(
        buf,
        x,
        y,
        width,
        &meta,
        Style::default().fg(palette.overlay1).bg(bg),
    );
}

/// Renders the Gallery mode body (caption/context strip on top, image below)
/// and returns the inner `Rect` reserved for the Kitty/half-block image.
pub(super) fn render_html_gallery_body(
    buf: &mut Buffer,
    body_rect: Rect,
    html: &PreviewHtmlView<'_>,
    palette: &Palette,
    bg: Color,
) -> Rect {
    if body_rect.is_empty() {
        return Rect::default();
    }
    let width = usize::from(body_rect.width);
    let mut y = body_rect.y;
    let max_caption_rows = body_rect.height.saturating_sub(4).min(4);
    let mut caption_rows_used = 0u16;

    // Row 1: bold accent title combining section heading and figure caption.
    let title_line = match (html.section_heading.is_empty(), html.caption.is_empty()) {
        (false, false) if html.caption != html.section_heading => {
            format!("{} \u{2014} {}", html.section_heading, html.caption)
        }
        (false, _) => html.section_heading.to_owned(),
        (true, false) => html.caption.to_owned(),
        (true, true) => String::new(),
    };
    if !title_line.is_empty() && caption_rows_used < max_caption_rows {
        let shown = truncate_right(&title_line, width);
        put_text(
            buf,
            body_rect.x,
            y,
            body_rect.width,
            &shown,
            Style::default()
                .fg(palette.accent)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        );
        y = y.saturating_add(1);
        caption_rows_used = caption_rows_used.saturating_add(1);
    }

    // Remaining caption rows (up to max_caption_rows): wrapped section note.
    if !html.section_note.is_empty() && caption_rows_used < max_caption_rows {
        let note_style = Style::default().fg(palette.text).bg(bg);
        for seg in wrap::wrap_line(html.section_note, width) {
            if caption_rows_used >= max_caption_rows || y >= body_rect.bottom() {
                break;
            }
            put_text(
                buf,
                body_rect.x,
                y,
                body_rect.width,
                &html.section_note[seg.byte_start..seg.byte_end],
                note_style,
            );
            y = y.saturating_add(1);
            caption_rows_used = caption_rows_used.saturating_add(1);
        }
    }

    if caption_rows_used > 0 && y < body_rect.bottom() {
        let sep = "\u{2500}".repeat(width);
        put_text(
            buf,
            body_rect.x,
            y,
            body_rect.width,
            &sep,
            Style::default().fg(palette.surface1).bg(bg),
        );
        y = y.saturating_add(1);
    }

    let image_rect = Rect::new(
        body_rect.x,
        y,
        body_rect.width,
        body_rect.bottom().saturating_sub(y),
    );
    if let Some(img) = html.active_image.as_ref() {
        if !img.use_kitty_graphics {
            body::render_halfblock_image(buf, image_rect, img, bg);
        }
    } else if let Some(err) = html.decode_error {
        let msg = format!("Unable to render image: {err}");
        let cy = image_rect.y + image_rect.height / 2;
        if cy < image_rect.bottom() {
            put_text(
                buf,
                image_rect.x,
                cy,
                image_rect.width,
                &msg,
                Style::default().fg(palette.red).bg(bg),
            );
        }
    }
    image_rect
}

fn truncate_right(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(text) <= max_width {
        return text.to_owned();
    }
    if max_width <= 1 {
        return "\u{2026}".to_owned();
    }
    let budget = max_width - 1;
    let mut width = 0usize;
    let mut end = 0usize;
    for (idx, ch) in text.char_indices() {
        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if width + cw > budget {
            break;
        }
        width += cw;
        end = idx + ch.len_utf8();
    }
    format!("{}\u{2026}", &text[..end])
}
