//! Audio waveform and scrubbable progress-bar renderer for the Quick Preview modal.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use super::super::palette::Palette;
use super::super::render::{put_right_text, put_text};
use super::PreviewAudioView;
use crate::app::file_preview_player::format_audio_time;

const WAVE_BLOCKS: [&str; 9] = [
    " ", "\u{2581}", "\u{2582}", "\u{2583}", "\u{2584}", "\u{2585}", "\u{2586}", "\u{2587}",
    "\u{2588}",
];

/// Renders the centered audio waveform, status/timestamp row, scrubbable
/// progress bar, and optional playback error notice. Returns the interactive
/// click-to-seek bounding rectangle.
pub(super) fn render_audio_body(
    buf: &mut Buffer,
    body: Rect,
    audio: &PreviewAudioView<'_>,
    palette: &Palette,
    bg: Color,
) -> Rect {
    if body.width < 12 || body.height < 2 {
        return Rect::default();
    }
    let chart_w = body
        .width
        .saturating_sub(4)
        .clamp(12.min(body.width), 72.min(body.width));
    let chart_x = body.x + body.width.saturating_sub(chart_w) / 2;

    let has_err = audio.playback_error.is_some();
    let wave_rows: u16 = if body.height >= 12 {
        5
    } else if body.height >= 9 {
        3
    } else if body.height >= 5 {
        1
    } else {
        0
    };
    let spacer: u16 = if wave_rows > 0 && body.height >= wave_rows + 4 {
        1
    } else {
        0
    };
    let err_rows: u16 = if has_err && body.height >= wave_rows + spacer + 4 {
        2
    } else {
        0
    };
    let total_h = wave_rows + spacer + 2 + err_rows;
    let top_y = body.y + body.height.saturating_sub(total_h) / 2;

    let played_cols = if audio.duration_ms == 0 {
        0usize
    } else {
        ((u128::from(audio.position_ms) * u128::from(chart_w)) / u128::from(audio.duration_ms))
            .min(u128::from(chart_w)) as usize
    };

    if wave_rows > 0 {
        render_waveform(
            buf,
            Rect::new(chart_x, top_y, chart_w, wave_rows),
            audio.waveform,
            played_cols,
            audio.position_ms > 0,
            palette,
            bg,
        );
    }

    let status_y = top_y + wave_rows + spacer;
    let bar_y = status_y + 1;
    let status_rect = Rect::new(chart_x, status_y, chart_w, 1);

    let (badge, badge_color) = if audio.playback_error.is_some() {
        ("\u{25b2} Playback error", palette.red)
    } else if audio.playing {
        ("\u{25b6} Playing", palette.green)
    } else if audio.finished {
        ("\u{25a0} Finished", palette.overlay1)
    } else {
        ("\u{25ae}\u{25ae} Paused", palette.yellow)
    };
    put_text(
        buf,
        status_rect.x,
        status_rect.y,
        status_rect.width,
        badge,
        Style::default()
            .fg(badge_color)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    );
    let time_label = format!(
        "{} / {}",
        format_audio_time(audio.position_ms),
        format_audio_time(audio.duration_ms)
    );
    if usize::from(chart_w) > badge.chars().count() + time_label.len() + 1 {
        put_right_text(
            buf,
            status_rect,
            status_rect.y,
            &time_label,
            Style::default()
                .fg(palette.text)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        );
    }

    if bar_y < body.bottom() {
        render_progress_bar(
            buf,
            chart_x,
            bar_y,
            chart_w,
            audio.position_ms,
            audio.duration_ms,
            palette,
            bg,
        );
    }

    if let Some(err) = audio.playback_error
        && err_rows > 0
        && bar_y + 2 < body.bottom()
    {
        let err_x = body.x + 2.min(body.width.saturating_sub(1));
        let err_w = body.width.saturating_sub(4).max(1);
        put_text(
            buf,
            err_x,
            bar_y + 2,
            err_w,
            err,
            Style::default().fg(palette.red).bg(bg),
        );
    }

    let seek_top = if wave_rows > 0 { top_y } else { bar_y };
    let seek_bottom = bar_y.min(body.bottom().saturating_sub(1));
    Rect::new(
        chart_x,
        seek_top,
        chart_w,
        seek_bottom.saturating_sub(seek_top) + 1,
    )
}

fn render_waveform(
    buf: &mut Buffer,
    area: Rect,
    bins: &[u8],
    played_cols: usize,
    has_progress: bool,
    palette: &Palette,
    bg: Color,
) {
    let cols = usize::from(area.width);
    let total_steps = usize::from(area.height) * 8;
    for col in 0..cols {
        let amp = sample_bin(bins, col, cols);
        let filled = ((usize::from(amp) * total_steps + 127) / 255).max(1);
        let fg = if col < played_cols {
            palette.accent
        } else if col == played_cols && has_progress {
            palette.text
        } else {
            palette.overlay0
        };
        let style = Style::default().fg(fg).bg(bg);
        let x = area.x + col as u16;
        for row_from_bottom in 0..area.height {
            let y = area.y + (area.height - 1 - row_from_bottom);
            let base = usize::from(row_from_bottom) * 8;
            let level = filled.saturating_sub(base).min(8);
            buf[(x, y)].set_symbol(WAVE_BLOCKS[level]).set_style(style);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_progress_bar(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    position_ms: u64,
    duration_ms: u64,
    palette: &Palette,
    bg: Color,
) {
    if width == 0 {
        return;
    }
    let max_idx = width.saturating_sub(1);
    let knob = if duration_ms == 0 {
        0u16
    } else {
        ((u128::from(position_ms) * u128::from(max_idx)) / u128::from(duration_ms))
            .min(u128::from(max_idx)) as u16
    };
    let played_style = Style::default().fg(palette.accent).bg(bg);
    let knob_style = Style::default()
        .fg(palette.text)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    let rem_style = Style::default().fg(palette.surface1).bg(bg);
    for i in 0..width {
        let (sym, style) = if i < knob {
            ("\u{2501}", played_style)
        } else if i == knob {
            ("\u{25cf}", knob_style)
        } else {
            ("\u{2500}", rem_style)
        };
        buf[(x + i, y)].set_symbol(sym).set_style(style);
    }
}

fn sample_bin(bins: &[u8], col: usize, cols: usize) -> u8 {
    if bins.is_empty() || cols == 0 {
        return 0;
    }
    let start = col * bins.len() / cols;
    let end = ((col + 1) * bins.len() / cols)
        .max(start + 1)
        .min(bins.len());
    bins[start..end].iter().copied().max().unwrap_or(0)
}
