//! Code-viewport line painting (line-number gutter, target highlight, search
//! match highlights, horizontal pan, scrollbar) and `Ctrl+Hover` link bar.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use unicode_width::UnicodeWidthChar;

use super::super::dialogs::contrast;
use super::super::palette::Palette;
use super::super::render::put_text;
use super::super::scroll::{ScrollMetrics, scrollbar_thumb};
use super::wrap::{TAB_WIDTH, WrapSegment, build_wrapped_layout, gutter_metrics};
use super::{FilePreviewView, PreviewImageView, SearchMatch};

pub(super) struct CodeBodyRender {
    pub scrollbar: Rect,
    pub metrics: Option<ScrollMetrics>,
    pub max_scroll: usize,
    pub viewport_rows: usize,
    pub top_line_idx: usize,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_code_body(
    buf: &mut Buffer,
    body: Rect,
    view: &FilePreviewView<'_>,
    first_line: usize,
    total_lines: usize,
    lines: &[String],
    palette: &Palette,
    bg: ratatui::style::Color,
) -> CodeBodyRender {
    let viewport_rows = usize::from(body.height.max(1));
    if lines.is_empty() {
        put_text(
            buf,
            body.x,
            body.y,
            body.width,
            "(empty file)",
            Style::default().fg(palette.overlay0).bg(bg),
        );
        return CodeBodyRender {
            scrollbar: Rect::default(),
            metrics: None,
            max_scroll: 0,
            viewport_rows,
            top_line_idx: 0,
        };
    }
    let target_bg = match palette.selection_bg {
        ratatui::style::Color::Reset => palette.surface0,
        color => color,
    };

    if view.wrap {
        let layout =
            build_wrapped_layout(lines, first_line, total_lines, body.width, viewport_rows);
        let max_scroll = layout.rows.len().saturating_sub(viewport_rows);
        let scroll = view.scroll.min(max_scroll);
        let top_line_idx = layout.rows.get(scroll).map_or(0, |row| row.line_idx);
        let metrics = ScrollMetrics {
            offset_from_bottom: max_scroll.saturating_sub(scroll),
            max_offset_from_bottom: max_scroll,
            viewport_rows,
        };
        let code_x = body.x + layout.gutter_w;
        for row in 0..usize::from(body.height) {
            let Some(visual) = layout.rows.get(scroll + row) else {
                break;
            };
            let y = body.y + row as u16;
            let line_no = first_line + visual.line_idx;
            let is_target = view.target_start.is_some_and(|start| {
                line_no >= start && line_no <= view.target_end.unwrap_or(start)
            });
            let row_bg = if is_target { target_bg } else { bg };
            if is_target {
                for col in body.x..body.x + layout.content_w {
                    buf[(col, y)]
                        .set_symbol(" ")
                        .set_style(Style::default().bg(row_bg));
                }
            }
            let bar = if is_target { "\u{258e}" } else { "\u{2502}" };
            let num_digits = layout.num_digits;
            let gutter_text = if visual.is_first {
                format!("{line_no:>num_digits$} {bar} ")
            } else {
                format!("{:>num_digits$} {bar} ", "")
            };
            let gutter_style = if is_target {
                Style::default()
                    .fg(palette.accent)
                    .bg(row_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(palette.overlay0).bg(row_bg)
            };
            put_text(buf, body.x, y, layout.gutter_w, &gutter_text, gutter_style);

            paint_wrapped_segment(
                buf,
                code_x,
                y,
                layout.code_w,
                &lines[visual.line_idx],
                visual.segment,
                visual.line_idx,
                view.matches,
                view.active_match,
                Style::default().fg(palette.text).bg(row_bg),
                palette,
            );
        }
        let scrollbar = draw_scrollbar(buf, body, layout.needs_scrollbar, metrics, palette, bg);
        return CodeBodyRender {
            scrollbar,
            metrics: Some(metrics),
            max_scroll,
            viewport_rows,
            top_line_idx,
        };
    }

    let needs_scrollbar = lines.len() > viewport_rows;
    let content_w = if needs_scrollbar {
        body.width.saturating_sub(1)
    } else {
        body.width
    };
    let max_scroll = lines.len().saturating_sub(viewport_rows);
    let scroll = view.scroll.min(max_scroll);
    let metrics = ScrollMetrics {
        offset_from_bottom: max_scroll.saturating_sub(scroll),
        max_offset_from_bottom: max_scroll,
        viewport_rows,
    };
    let (num_digits, gutter_w) = gutter_metrics(first_line, total_lines, lines.len(), content_w);
    let code_x = body.x + gutter_w;
    let code_w = usize::from(content_w.saturating_sub(gutter_w));

    for row in 0..usize::from(body.height) {
        let idx = scroll + row;
        if idx >= lines.len() {
            break;
        }
        let y = body.y + row as u16;
        let line_no = first_line + idx;
        let is_target = view
            .target_start
            .is_some_and(|start| line_no >= start && line_no <= view.target_end.unwrap_or(start));
        let row_bg = if is_target { target_bg } else { bg };
        if is_target {
            for col in body.x..body.x + content_w {
                buf[(col, y)]
                    .set_symbol(" ")
                    .set_style(Style::default().bg(row_bg));
            }
        }
        let bar = if is_target { "\u{258e}" } else { "\u{2502}" };
        let gutter_text = format!("{line_no:>num_digits$} {bar} ");
        let gutter_style = if is_target {
            Style::default()
                .fg(palette.accent)
                .bg(row_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.overlay0).bg(row_bg)
        };
        put_text(buf, body.x, y, gutter_w, &gutter_text, gutter_style);

        paint_code_line(
            buf,
            code_x,
            y,
            code_w,
            &lines[idx],
            view.horiz_scroll,
            idx,
            view.matches,
            view.active_match,
            Style::default().fg(palette.text).bg(row_bg),
            palette,
        );
    }

    let scrollbar = draw_scrollbar(buf, body, needs_scrollbar, metrics, palette, bg);
    CodeBodyRender {
        scrollbar,
        metrics: Some(metrics),
        max_scroll,
        viewport_rows,
        top_line_idx: scroll.min(lines.len().saturating_sub(1)),
    }
}

fn draw_scrollbar(
    buf: &mut Buffer,
    body: Rect,
    needs_scrollbar: bool,
    metrics: ScrollMetrics,
    palette: &Palette,
    bg: Color,
) -> Rect {
    if !needs_scrollbar {
        return Rect::default();
    }
    let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
    if let Some(thumb) = scrollbar_thumb(metrics, track) {
        for y in track.y..track.bottom() {
            buf[(track.x, y)]
                .set_symbol("\u{2590}")
                .set_style(Style::default().fg(palette.overlay0).bg(bg));
        }
        for y in thumb.top..thumb.top.saturating_add(thumb.len) {
            buf[(track.x, y)]
                .set_symbol("\u{2590}")
                .set_style(Style::default().fg(palette.overlay1).bg(bg));
        }
    }
    track
}

#[allow(clippy::too_many_arguments)]
fn paint_wrapped_segment(
    buf: &mut Buffer,
    start_x: u16,
    y: u16,
    width: usize,
    raw: &str,
    segment: WrapSegment,
    line_idx: usize,
    matches: &[SearchMatch],
    active_match: Option<usize>,
    base_style: Style,
    palette: &Palette,
) {
    if width == 0 || segment.byte_start >= segment.byte_end {
        return;
    }
    let active_style = Style::default()
        .fg(contrast(palette))
        .bg(palette.yellow)
        .add_modifier(Modifier::BOLD);
    let match_style = Style::default()
        .fg(palette.yellow)
        .bg(palette.surface1)
        .add_modifier(Modifier::BOLD);

    let mut dx = 0usize;
    let mut logical_col = segment.col_start;
    for (rel_idx, ch) in raw[segment.byte_start..segment.byte_end].char_indices() {
        let byte_idx = segment.byte_start + rel_idx;
        let style = match_style_for_byte(
            line_idx,
            byte_idx,
            matches,
            active_match,
            base_style,
            match_style,
            active_style,
        );
        if ch == '\t' {
            let spaces = TAB_WIDTH - (logical_col % TAB_WIDTH);
            let drawn = spaces.min(width.saturating_sub(dx));
            for _ in 0..drawn {
                buf[(start_x + dx as u16, y)]
                    .set_symbol(" ")
                    .set_style(style);
                dx += 1;
            }
            logical_col += spaces;
            continue;
        }
        if ch.is_control() {
            continue;
        }
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if cw == 0 {
            continue;
        }
        if dx + cw > width {
            break;
        }
        let mut s = [0u8; 4];
        buf[(start_x + dx as u16, y)]
            .set_symbol(ch.encode_utf8(&mut s))
            .set_style(style);
        if cw == 2 && dx + 1 < width {
            buf[(start_x + dx as u16 + 1, y)]
                .set_symbol("")
                .set_style(style);
        }
        dx += cw;
        logical_col += cw;
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_code_line(
    buf: &mut Buffer,
    start_x: u16,
    y: u16,
    width: usize,
    raw: &str,
    horiz_scroll: usize,
    line_idx: usize,
    matches: &[SearchMatch],
    active_match: Option<usize>,
    base_style: Style,
    palette: &Palette,
) {
    if width == 0 {
        return;
    }
    let active_style = Style::default()
        .fg(contrast(palette))
        .bg(palette.yellow)
        .add_modifier(Modifier::BOLD);
    let match_style = Style::default()
        .fg(palette.yellow)
        .bg(palette.surface1)
        .add_modifier(Modifier::BOLD);

    let mut visual_col = 0usize;
    let mut clipped_right = false;
    for (byte_idx, ch) in raw.char_indices() {
        let style = match_style_for_byte(
            line_idx,
            byte_idx,
            matches,
            active_match,
            base_style,
            match_style,
            active_style,
        );
        if ch == '\t' {
            let spaces = TAB_WIDTH - (visual_col % TAB_WIDTH);
            for _ in 0..spaces {
                if visual_col >= horiz_scroll {
                    let dx = visual_col - horiz_scroll;
                    if dx >= width {
                        clipped_right = true;
                        break;
                    }
                    buf[(start_x + dx as u16, y)]
                        .set_symbol(" ")
                        .set_style(style);
                }
                visual_col += 1;
            }
            if clipped_right {
                break;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if cw == 0 {
            continue;
        }
        if visual_col + cw <= horiz_scroll {
            visual_col += cw;
            continue;
        }
        if visual_col < horiz_scroll {
            buf[(start_x, y)].set_symbol(" ").set_style(style);
            visual_col += cw;
            continue;
        }
        let dx = visual_col - horiz_scroll;
        if dx + cw > width {
            clipped_right = true;
            break;
        }
        let mut s = [0u8; 4];
        buf[(start_x + dx as u16, y)]
            .set_symbol(ch.encode_utf8(&mut s))
            .set_style(style);
        if cw == 2 && dx + 1 < width {
            buf[(start_x + dx as u16 + 1, y)]
                .set_symbol("")
                .set_style(style);
        }
        visual_col += cw;
    }
    if clipped_right && width > 1 {
        buf[(start_x + (width - 1) as u16, y)]
            .set_symbol("\u{203a}")
            .set_style(
                Style::default()
                    .fg(palette.overlay0)
                    .bg(base_style.bg.unwrap_or(palette.panel_bg)),
            );
    }
}

fn match_style_for_byte(
    line_idx: usize,
    byte_idx: usize,
    matches: &[SearchMatch],
    active_match: Option<usize>,
    base_style: Style,
    match_style: Style,
    active_style: Style,
) -> Style {
    if matches.is_empty() {
        return base_style;
    }
    let start = matches.partition_point(|m| m.line_idx < line_idx);
    for (offset, m) in matches[start..].iter().enumerate() {
        if m.line_idx != line_idx {
            break;
        }
        if byte_idx >= m.byte_start && byte_idx < m.byte_end {
            return if active_match == Some(start + offset) {
                active_style
            } else {
                match_style
            };
        }
    }
    base_style
}

/// Renders an RGBA image into terminal cells via 24-bit TrueColor half-blocks
/// (`▀`) when host Kitty graphics are disabled, preserving aspect ratio.
pub(super) fn render_halfblock_image(
    buf: &mut Buffer,
    body: Rect,
    img: &PreviewImageView<'_>,
    bg: Color,
) {
    if body.is_empty() || img.width == 0 || img.height == 0 {
        return;
    }
    let avail_w = u32::from(body.width);
    let avail_h = u32::from(body.height) * 2;
    let scale = (avail_w as f64 / img.width as f64)
        .min(avail_h as f64 / img.height as f64)
        .min(1.0);
    let draw_w = ((img.width as f64 * scale).round() as u32).clamp(1, avail_w);
    let draw_h = ((img.height as f64 * scale).round() as u32).clamp(1, avail_h);
    let cell_rows = draw_h.div_ceil(2).min(u32::from(body.height));
    let ox = body.x + ((avail_w.saturating_sub(draw_w)) / 2) as u16;
    let oy = body.y + ((u32::from(body.height).saturating_sub(cell_rows)) / 2) as u16;
    let bg_rgb = color_to_rgb(bg);

    for cy in 0..cell_rows {
        let py_top = cy * 2;
        let py_bot = py_top + 1;
        for cx in 0..draw_w {
            let sx = ((u64::from(cx) * u64::from(img.width)) / u64::from(draw_w)) as u32;
            let sy_top = ((u64::from(py_top) * u64::from(img.height)) / u64::from(draw_h)) as u32;
            let top = sample_rgb(img, sx, sy_top, bg_rgb);
            let bot = if py_bot < draw_h {
                let sy_bot =
                    ((u64::from(py_bot) * u64::from(img.height)) / u64::from(draw_h)) as u32;
                sample_rgb(img, sx, sy_bot, bg_rgb)
            } else {
                bg_rgb
            };
            buf[(ox + cx as u16, oy + cy as u16)]
                .set_symbol("\u{2580}")
                .set_style(
                    Style::default()
                        .fg(Color::Rgb(top.0, top.1, top.2))
                        .bg(Color::Rgb(bot.0, bot.1, bot.2)),
                );
        }
    }
}

fn sample_rgb(img: &PreviewImageView<'_>, x: u32, y: u32, bg: (u8, u8, u8)) -> (u8, u8, u8) {
    let x = x.min(img.width.saturating_sub(1)) as usize;
    let y = y.min(img.height.saturating_sub(1)) as usize;
    let idx = (y * img.width as usize + x) * 4;
    if idx + 3 >= img.rgba.len() {
        return bg;
    }
    let a = u16::from(img.rgba[idx + 3]);
    let inv = 255 - a;
    let blend = |fg: u8, bg_c: u8| ((u16::from(fg) * a + u16::from(bg_c) * inv) / 255) as u8;
    (
        blend(img.rgba[idx], bg.0),
        blend(img.rgba[idx + 1], bg.1),
        blend(img.rgba[idx + 2], bg.2),
    )
}

fn color_to_rgb(color: Color) -> (u8, u8, u8) {
    match color {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (24, 24, 37),
    }
}
