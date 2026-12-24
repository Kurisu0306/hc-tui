//! Footer row, path truncation helper, and zero-overhead `Ctrl+Hover` link bar
//! for the Quick Preview modal.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::super::dialogs::contrast;
use super::super::palette::Palette;
use super::super::render::{put_right_text, put_text};
use super::{FilePreviewView, FilePreviewViewStatus, PreviewHtmlMode};

pub(super) fn render_footer(
    buf: &mut Buffer,
    inner: Rect,
    view: &FilePreviewView<'_>,
    top_line_idx: usize,
    palette: &Palette,
    bg: ratatui::style::Color,
) {
    let y = inner.bottom() - 1;
    let is_image = matches!(view.status, FilePreviewViewStatus::Image(_));
    let is_audio = matches!(view.status, FilePreviewViewStatus::Audio(_));
    let right_text = if view.copied_badge {
        "copied path".to_owned()
    } else if let FilePreviewViewStatus::Html(ref doc) = view.status {
        match doc.mode {
            PreviewHtmlMode::Gallery => format!("{}/{}", doc.image_idx + 1, doc.image_count),
            PreviewHtmlMode::Reader | PreviewHtmlMode::Source => {
                if doc.lines.is_empty() {
                    "0 lines".to_owned()
                } else {
                    let top = 1 + top_line_idx.min(doc.lines.len().saturating_sub(1));
                    format!("L{top}/{}", doc.total_lines)
                }
            }
        }
    } else if let FilePreviewViewStatus::Ready {
        first_line,
        total_lines,
        lines,
        ..
    } = view.status
    {
        if lines.is_empty() {
            "0 lines".to_owned()
        } else {
            let top = first_line + top_line_idx.min(lines.len().saturating_sub(1));
            format!("L{top}/{total_lines}")
        }
    } else {
        String::new()
    };
    let right_w = u16::try_from(right_text.len()).unwrap_or(0);
    let left_w = inner.width.saturating_sub(right_w + 1);
    let hints: std::borrow::Cow<'static, str> = if view.search_focused {
        "enter confirm \u{00b7} \u{2191}\u{2193} scroll \u{00b7} esc clear".into()
    } else if let FilePreviewViewStatus::Html(ref doc) = view.status {
        html_footer_hints(doc, view.wrap, usize::from(left_w)).into()
    } else if is_audio && view.has_external_opener {
        "space play/pause \u{00b7} \u{2190}/\u{2192} seek \u{00b1}5s \u{00b7} r replay \u{00b7} c copy \u{00b7} o open \u{00b7} esc close".into()
    } else if is_audio {
        "space play/pause \u{00b7} \u{2190}/\u{2192} seek \u{00b1}5s \u{00b7} r replay \u{00b7} c copy \u{00b7} esc close".into()
    } else if is_image && view.has_external_opener {
        "c copy path \u{00b7} o open \u{00b7} esc close".into()
    } else if is_image {
        "c copy path \u{00b7} esc close".into()
    } else if view.wrap && view.has_external_opener {
        "j/k scroll \u{00b7} w wrap \u{00b7} / search \u{00b7} e edit \u{00b7} c copy \u{00b7} o open \u{00b7} esc close".into()
    } else if view.wrap {
        "j/k scroll \u{00b7} w wrap \u{00b7} / search \u{00b7} e edit \u{00b7} c copy \u{00b7} esc close".into()
    } else if view.has_external_opener {
        "j/k scroll \u{00b7} h/l pan \u{00b7} w wrap \u{00b7} / search \u{00b7} e edit \u{00b7} c copy \u{00b7} o open \u{00b7} esc close".into()
    } else {
        "j/k scroll \u{00b7} h/l pan \u{00b7} w wrap \u{00b7} / search \u{00b7} e edit \u{00b7} c copy \u{00b7} esc close".into()
    };
    put_text(
        buf,
        inner.x,
        y,
        left_w,
        &hints,
        Style::default().fg(palette.overlay0).bg(bg),
    );
    if !right_text.is_empty() {
        let right_style = if view.copied_badge {
            Style::default()
                .fg(palette.green)
                .bg(bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.overlay1).bg(bg)
        };
        put_right_text(
            buf,
            Rect::new(inner.x, y, inner.width, 1),
            y,
            &right_text,
            right_style,
        );
    }
}

fn html_footer_hints(doc: &super::PreviewHtmlView<'_>, wrap: bool, budget: usize) -> String {
    let mut full: Vec<&str> = Vec::new();
    match doc.mode {
        PreviewHtmlMode::Gallery => {
            full.push("\u{2190}/\u{2192} image");
            full.push("t reader");
            full.push("s source");
        }
        PreviewHtmlMode::Reader => {
            full.push("j/k scroll");
            if !wrap {
                full.push("h/l pan");
            }
            full.push("w wrap");
            full.push("/ search");
            if doc.image_count > 0 {
                full.push("t gallery");
            }
            full.push("s source");
        }
        PreviewHtmlMode::Source => {
            full.push("j/k scroll");
            if !wrap {
                full.push("h/l pan");
            }
            full.push("w wrap");
            full.push("/ search");
            full.push(if doc.image_count > 0 {
                "s gallery"
            } else {
                "s reader"
            });
            full.push("e edit");
        }
    }
    full.push("o browser");
    full.push("c copy");
    full.push("esc close");
    let wide = full.join(" \u{00b7} ");
    if UnicodeWidthStr::width(wide.as_str()) <= budget {
        return wide;
    }

    // Compact fallback keeps mode switches and `o browser` visible even inside
    // narrow (~80-column) terminals.
    let mut compact: Vec<&str> = Vec::new();
    match doc.mode {
        PreviewHtmlMode::Gallery => {
            compact.push("\u{2190}/\u{2192}");
            compact.push("t reader");
            compact.push("s src");
        }
        PreviewHtmlMode::Reader => {
            compact.push("/");
            if doc.image_count > 0 {
                compact.push("t gallery");
            }
            compact.push("s src");
        }
        PreviewHtmlMode::Source => {
            compact.push(if doc.image_count > 0 {
                "s gallery"
            } else {
                "s reader"
            });
            compact.push("e edit");
        }
    }
    compact.push("o browser");
    compact.push("c copy");
    compact.push("esc");
    compact.join(" \u{00b7} ")
}

pub(super) fn left_truncate_path(path: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(path) <= max_width {
        return path.to_owned();
    }
    if max_width <= 1 {
        return "\u{2026}".to_owned();
    }
    let budget = max_width - 1;
    let mut width = 0usize;
    let mut keep_from = path.len();
    for (idx, ch) in path.char_indices().rev() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if width + cw > budget {
            break;
        }
        width += cw;
        keep_from = idx;
    }
    format!("\u{2026}{}", &path[keep_from..])
}

/// Renders the subtle 1-row `Ctrl+Hover` link hint strip at the bottom of `pane_area`.
pub(crate) fn render_link_hover_bar(
    buf: &mut Buffer,
    pane_area: Rect,
    label: &str,
    hint: &str,
    palette: &Palette,
) -> Option<Rect> {
    if pane_area.is_empty() {
        return None;
    }
    let bar = Rect::new(
        pane_area.x,
        pane_area.y + pane_area.height.saturating_sub(1),
        pane_area.width,
        1,
    );
    let base = Style::default().fg(palette.text).bg(palette.panel_bg);
    for x in bar.x..bar.right() {
        buf[(x, bar.y)].set_symbol(" ").set_style(base);
    }
    let badge = " LINK ";
    let badge_style = Style::default()
        .fg(contrast(palette))
        .bg(palette.accent)
        .add_modifier(Modifier::BOLD);
    put_text(buf, bar.x, bar.y, bar.width, badge, badge_style);
    let after_badge = bar.x + (badge.len() as u16).min(bar.width);
    let hint_text = format!(" {hint} ");
    let hint_w = u16::try_from(UnicodeWidthStr::width(hint_text.as_str())).unwrap_or(0);
    let label_area_w = bar
        .right()
        .saturating_sub(after_badge)
        .saturating_sub(hint_w + 1);
    if label_area_w > 1 {
        let shown = left_truncate_path(label, usize::from(label_area_w.saturating_sub(1)));
        put_text(
            buf,
            after_badge + 1,
            bar.y,
            label_area_w.saturating_sub(1),
            &shown,
            base,
        );
    }
    if hint_w > 0 && bar.width > badge.len() as u16 + hint_w {
        put_right_text(
            buf,
            bar,
            bar.y,
            &hint_text,
            Style::default().fg(palette.overlay1).bg(palette.panel_bg),
        );
    }
    Some(bar)
}
