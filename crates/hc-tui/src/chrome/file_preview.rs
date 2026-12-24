//! Quick Preview modal chrome for clicked file links (hc-tui only).

#[path = "file_preview_audio.rs"]
mod audio;
#[path = "file_preview_bars.rs"]
mod bars;
#[path = "file_preview_body.rs"]
mod body;
#[path = "file_preview_html.rs"]
mod html;
#[path = "file_preview_wrap.rs"]
pub(crate) mod wrap;

pub(crate) use bars::render_link_hover_bar;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use super::dialogs::{button, contrast};
use super::help::CursorState;
use super::palette::Palette;
use super::popup_frame::{self, PopupChrome, overlay_bg};
use super::render::{put_right_text, put_text};
use super::scroll::ScrollMetrics;
use super::text_editor::{self, TextEditor};

/// A single case-insensitive match within a preview line (byte offsets in raw line).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SearchMatch {
    pub line_idx: usize,
    pub byte_start: usize,
    pub byte_end: usize,
}

/// View model passed from `app::file_preview` to the renderer.
pub(crate) struct FilePreviewView<'a> {
    pub machine: Option<&'a str>,
    pub display_path: &'a str,
    pub location: &'a str,
    pub status: FilePreviewViewStatus<'a>,
    pub target_start: Option<usize>,
    pub target_end: Option<usize>,
    pub scroll: usize,
    pub horiz_scroll: usize,
    pub wrap: bool,
    pub search_focused: bool,
    pub query: &'a TextEditor,
    pub matches: &'a [SearchMatch],
    pub active_match: Option<usize>,
    pub has_external_opener: bool,
    pub copied_badge: bool,
}

/// Image metadata and RGBA buffer passed from `app::file_preview` to the renderer.
pub(crate) struct PreviewImageView<'a> {
    pub format_label: &'a str,
    pub orig_width: u32,
    pub orig_height: u32,
    pub width: u32,
    pub height: u32,
    pub file_bytes: usize,
    pub rgba: &'a [u8],
    pub use_kitty_graphics: bool,
}

/// Audio metadata, waveform bins, and live playback state for the renderer.
pub(crate) struct PreviewAudioView<'a> {
    pub format_label: &'a str,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub file_bytes: usize,
    pub waveform: &'a [u8],
    pub playing: bool,
    pub finished: bool,
    pub playback_error: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewHtmlMode {
    Gallery,
    Reader,
    Source,
}

/// HTML report view state passed from `app::file_preview` to the renderer.
pub(crate) struct PreviewHtmlView<'a> {
    pub title: &'a str,
    pub file_bytes: usize,
    pub mode: PreviewHtmlMode,
    pub image_idx: usize,
    pub image_count: usize,
    pub section_heading: &'a str,
    pub section_note: &'a str,
    pub caption: &'a str,
    pub active_image: Option<PreviewImageView<'a>>,
    pub decode_error: Option<&'a str>,
    pub lines: &'a [String],
    pub total_lines: usize,
    pub truncated: bool,
}

pub(crate) enum FilePreviewViewStatus<'a> {
    Loading,
    Error(&'a str),
    Ready {
        first_line: usize,
        total_lines: usize,
        lines: &'a [String],
        truncated: bool,
    },
    Image(PreviewImageView<'a>),
    Audio(PreviewAudioView<'a>),
    Html(Box<PreviewHtmlView<'a>>),
}

/// Rendered hit rectangles and scroll metrics returned to `App`.
#[derive(Default)]
pub(crate) struct FilePreviewRender {
    pub area: Rect,
    pub body: Rect,
    pub image_area: Rect,
    pub cancel: Rect,
    pub scrollbar: Rect,
    pub audio_seek_bar: Rect,
    pub metrics: Option<ScrollMetrics>,
    pub max_scroll: usize,
    pub viewport_rows: usize,
    pub top_line_idx: usize,
    pub cursor: Option<CursorState>,
}

/// Computes the responsive border size for the file preview modal.
pub(crate) fn modal_border_size(host: Rect) -> (u16, u16) {
    let w = ((u32::from(host.width) * 86) / 100) as u16;
    let h = ((u32::from(host.height) * 84) / 100) as u16;
    let max_w = host.width.saturating_sub(2).max(24).min(host.width);
    let max_h = host.height.saturating_sub(2).max(10).min(host.height);
    (w.clamp(24.min(max_w), max_w), h.clamp(10.min(max_h), max_h))
}

/// Computes the exact `(body_width, viewport_rows)` that `render` gives the
/// preview code area for a given host rectangle.
pub(crate) fn preview_body_size(host: Rect) -> (u16, usize) {
    let (bw, bh) = modal_border_size(host);
    if let Some(geom) =
        super::popup_geometry::resolve_from_border_size(host, bw, bh, 24, 10, PopupChrome::Standard)
    {
        (
            geom.inner.width,
            usize::from(geom.inner.height.saturating_sub(3).max(1)),
        )
    } else {
        (
            bw.saturating_sub(6).max(1),
            usize::from(bh.saturating_sub(7).max(1)),
        )
    }
}

/// Renders the centered file preview modal over an already dimmed backdrop.
pub(crate) fn render(
    buf: &mut Buffer,
    view: &FilePreviewView<'_>,
    palette: &Palette,
    shadow: bool,
) -> Option<FilePreviewRender> {
    let (bw, bh) = modal_border_size(buf.area);
    let geom = popup_frame::open_from_border_size(
        buf,
        buf.area,
        bw,
        bh,
        24,
        10,
        palette.accent,
        PopupChrome::Standard,
        palette,
        shadow,
    )?;
    let inner = geom.inner;
    if inner.width < 20 || inner.height < 5 {
        return None;
    }
    let bg = overlay_bg(palette);

    let close_label = if view.search_focused {
        " esc back "
    } else {
        " esc close "
    };
    let close_w = close_label.len() as u16;
    let close = Rect::new(inner.right().saturating_sub(close_w), inner.y, close_w, 1);
    button(
        buf,
        close,
        close_label,
        Style::default()
            .fg(contrast(palette))
            .bg(palette.accent)
            .add_modifier(Modifier::BOLD),
    );
    let title_w = inner.width.saturating_sub(close_w + 1);
    render_header_title(buf, inner.x, inner.y, title_w, view, palette, bg);

    let cursor = render_sub_row(buf, inner.x, inner.y + 1, inner.width, view, palette, bg);
    let body_rect = Rect::new(
        inner.x,
        inner.y + 2,
        inner.width,
        inner.height.saturating_sub(3),
    );
    let mut audio_seek_bar = Rect::default();
    let mut image_area = Rect::default();
    let mut top_line_idx = 0usize;
    let (scrollbar, metrics, max_scroll, viewport_rows) = match view.status {
        FilePreviewViewStatus::Loading => {
            let msg = format!("Loading {}...", view.display_path);
            let y = body_rect.y + body_rect.height / 2;
            put_text(
                buf,
                body_rect.x,
                y,
                body_rect.width,
                &msg,
                Style::default().fg(palette.overlay1).bg(bg),
            );
            (
                Rect::default(),
                None,
                0,
                usize::from(body_rect.height.max(1)),
            )
        }
        FilePreviewViewStatus::Error(err) => {
            render_error_body(buf, body_rect, err, view.has_external_opener, palette, bg);
            (
                Rect::default(),
                None,
                0,
                usize::from(body_rect.height.max(1)),
            )
        }
        FilePreviewViewStatus::Ready {
            first_line,
            total_lines,
            lines,
            ..
        } => {
            let res = body::render_code_body(
                buf,
                body_rect,
                view,
                first_line,
                total_lines,
                lines,
                palette,
                bg,
            );
            top_line_idx = res.top_line_idx;
            (
                res.scrollbar,
                res.metrics,
                res.max_scroll,
                res.viewport_rows,
            )
        }
        FilePreviewViewStatus::Image(ref img) => {
            image_area = body_rect;
            if !img.use_kitty_graphics {
                body::render_halfblock_image(buf, body_rect, img, bg);
            }
            (
                Rect::default(),
                None,
                0,
                usize::from(body_rect.height.max(1)),
            )
        }
        FilePreviewViewStatus::Audio(ref track) => {
            audio_seek_bar = audio::render_audio_body(buf, body_rect, track, palette, bg);
            (
                Rect::default(),
                None,
                0,
                usize::from(body_rect.height.max(1)),
            )
        }
        FilePreviewViewStatus::Html(ref doc) => match doc.mode {
            PreviewHtmlMode::Gallery => {
                image_area = html::render_html_gallery_body(buf, body_rect, doc, palette, bg);
                (
                    Rect::default(),
                    None,
                    0,
                    usize::from(body_rect.height.max(1)),
                )
            }
            PreviewHtmlMode::Reader | PreviewHtmlMode::Source => {
                let res = body::render_code_body(
                    buf,
                    body_rect,
                    view,
                    1,
                    doc.total_lines,
                    doc.lines,
                    palette,
                    bg,
                );
                top_line_idx = res.top_line_idx;
                (
                    res.scrollbar,
                    res.metrics,
                    res.max_scroll,
                    res.viewport_rows,
                )
            }
        },
    };

    bars::render_footer(buf, inner, view, top_line_idx, palette, bg);
    Some(FilePreviewRender {
        area: geom.outer,
        body: body_rect,
        image_area,
        cancel: close,
        scrollbar,
        audio_seek_bar,
        metrics,
        max_scroll,
        viewport_rows,
        top_line_idx,
        cursor,
    })
}

fn render_header_title(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    view: &FilePreviewView<'_>,
    palette: &Palette,
    bg: ratatui::style::Color,
) {
    if width == 0 {
        return;
    }
    let mut cur_x = x;
    let end_x = x + width;
    if let Some(machine) = view.machine {
        let badge = format!("{machine} \u{00b7} ");
        let bw = u16::try_from(UnicodeWidthStr::width(badge.as_str()))
            .unwrap_or(u16::MAX)
            .min(end_x.saturating_sub(cur_x));
        put_text(
            buf,
            cur_x,
            y,
            bw,
            &badge,
            Style::default()
                .fg(palette.mauve)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        );
        cur_x = cur_x.saturating_add(bw);
    }
    let loc_suffix = if view.location.is_empty() {
        String::new()
    } else {
        format!(" {}", view.location)
    };
    let trunc_badge = match view.status {
        FilePreviewViewStatus::Ready {
            truncated: true, ..
        } => " [partial]",
        FilePreviewViewStatus::Html(ref doc)
            if doc.mode == PreviewHtmlMode::Source && doc.truncated =>
        {
            " [partial]"
        }
        _ => "",
    };
    let suffix_w =
        UnicodeWidthStr::width(loc_suffix.as_str()) + UnicodeWidthStr::width(trunc_badge);
    let path_budget = usize::from(end_x.saturating_sub(cur_x)).saturating_sub(suffix_w);
    let path_text = bars::left_truncate_path(view.display_path, path_budget);
    let pw = u16::try_from(UnicodeWidthStr::width(path_text.as_str()))
        .unwrap_or(u16::MAX)
        .min(end_x.saturating_sub(cur_x));
    put_text(
        buf,
        cur_x,
        y,
        pw,
        &path_text,
        Style::default()
            .fg(palette.text)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    );
    cur_x = cur_x.saturating_add(pw);

    if !loc_suffix.is_empty() && cur_x < end_x {
        let lw = u16::try_from(UnicodeWidthStr::width(loc_suffix.as_str()))
            .unwrap_or(u16::MAX)
            .min(end_x.saturating_sub(cur_x));
        put_text(
            buf,
            cur_x,
            y,
            lw,
            &loc_suffix,
            Style::default()
                .fg(palette.accent)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        );
        cur_x = cur_x.saturating_add(lw);
    }
    if !trunc_badge.is_empty() && cur_x < end_x {
        put_text(
            buf,
            cur_x,
            y,
            end_x.saturating_sub(cur_x),
            trunc_badge,
            Style::default().fg(palette.yellow).bg(bg),
        );
    }
}

fn render_sub_row(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    view: &FilePreviewView<'_>,
    palette: &Palette,
    bg: ratatui::style::Color,
) -> Option<CursorState> {
    if let FilePreviewViewStatus::Image(ref img) = view.status {
        let size = crate::app::file_preview_image::format_byte_size(img.file_bytes);
        let meta = format!(
            "{} \u{00b7} {} \u{00d7} {} \u{00b7} {size}",
            img.format_label, img.orig_width, img.orig_height
        );
        put_text(
            buf,
            x,
            y,
            width,
            &meta,
            Style::default().fg(palette.overlay1).bg(bg),
        );
        return None;
    }
    if let FilePreviewViewStatus::Audio(ref track) = view.status {
        let rate = crate::app::file_preview_player::format_sample_rate(track.sample_rate);
        let ch = if track.channels == 1 {
            "Mono"
        } else {
            "Stereo"
        };
        let dur = crate::app::file_preview_player::format_audio_time(track.duration_ms);
        let size = crate::app::file_preview_image::format_byte_size(track.file_bytes);
        let meta = format!(
            "{} \u{00b7} {rate} \u{00b7} {ch} \u{00b7} {dur} \u{00b7} {size}",
            track.format_label
        );
        put_text(
            buf,
            x,
            y,
            width,
            &meta,
            Style::default().fg(palette.overlay1).bg(bg),
        );
        return None;
    }
    if let FilePreviewViewStatus::Html(ref doc) = view.status
        && !view.search_focused
        && view.query.as_str().is_empty()
    {
        html::render_html_sub_row(buf, x, y, width, doc, palette, bg);
        return None;
    }
    if view.search_focused {
        put_text(
            buf,
            x,
            y,
            2.min(width),
            "/ ",
            Style::default()
                .fg(palette.accent)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        );
        let match_info = match_counter_label(view.query.as_str(), view.matches, view.active_match);
        let info_w = u16::try_from(match_info.len()).unwrap_or(0);
        let field_w = width.saturating_sub(2 + info_w + 1);
        let cursor = text_editor::render(
            buf,
            Rect::new(x + 2, y, field_w, 1),
            view.query,
            Style::default().fg(palette.text).bg(bg),
        );
        if !match_info.is_empty() {
            put_right_text(
                buf,
                Rect::new(x, y, width, 1),
                y,
                &match_info,
                Style::default().fg(palette.overlay1).bg(bg),
            );
        }
        return cursor;
    }
    if !view.query.as_str().is_empty() {
        let info = match_counter_label(view.query.as_str(), view.matches, view.active_match);
        let line = format!("/ {}  {info}  (n/N next/prev, esc clear)", view.query);
        put_text(
            buf,
            x,
            y,
            width,
            &line,
            Style::default().fg(palette.overlay1).bg(bg),
        );
        return None;
    }
    let sep = "\u{2500}".repeat(usize::from(width));
    put_text(
        buf,
        x,
        y,
        width,
        &sep,
        Style::default().fg(palette.surface1).bg(bg),
    );
    None
}

fn render_error_body(
    buf: &mut Buffer,
    body: Rect,
    err: &str,
    has_external_opener: bool,
    palette: &Palette,
    bg: ratatui::style::Color,
) {
    let mut y = body.y + 1.min(body.height.saturating_sub(1));
    let err_style = Style::default()
        .fg(palette.red)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    for seg in wrap::wrap_line(err, usize::from(body.width)) {
        if y >= body.bottom() {
            break;
        }
        put_text(
            buf,
            body.x,
            y,
            body.width,
            &err[seg.byte_start..seg.byte_end],
            err_style,
        );
        y = y.saturating_add(1);
    }
    let hint_y = y.saturating_add(1);
    if hint_y < body.bottom() {
        let hint = if has_external_opener {
            "Press e to edit, c to copy path, o to open externally, or Esc to close."
        } else {
            "Press e to edit, c to copy path, or Esc to close."
        };
        let hint_style = Style::default().fg(palette.overlay1).bg(bg);
        let mut hy = hint_y;
        for seg in wrap::wrap_line(hint, usize::from(body.width)) {
            if hy >= body.bottom() {
                break;
            }
            put_text(
                buf,
                body.x,
                hy,
                body.width,
                &hint[seg.byte_start..seg.byte_end],
                hint_style,
            );
            hy = hy.saturating_add(1);
        }
    }
}

fn match_counter_label(query: &str, matches: &[SearchMatch], active: Option<usize>) -> String {
    if query.is_empty() {
        return String::new();
    }
    match active {
        Some(idx) if !matches.is_empty() => format!("{}/{}", idx + 1, matches.len()),
        _ => "0/0".to_owned(),
    }
}
