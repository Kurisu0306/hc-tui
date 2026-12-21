//! Keyboard, paste/IME text, and mouse input handling for the Quick Preview modal.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::layout::{Position, Rect};

use super::App;
use super::input::{MouseButton, MouseEventKind, MouseInput, TerminalKey};

impl App {
    pub(super) fn handle_file_preview_key(&mut self, key: &TerminalKey) {
        let combo = crate::input::terminal_key_of(key);
        let (code, modifiers) = crate::config::normalize_key_combo((combo.code, combo.modifiers));
        let character = crate::keybind_help::keybind_help_text_char(key);
        let viewport = self.file_preview_hits.viewport_rows.max(1);
        let body_w = self.preview_body_width();
        let top_line_idx = self.file_preview_hits.top_line_idx;
        let max_scroll = self.file_preview_hits.max_scroll;
        let Some(modal) = self.file_preview.as_mut() else {
            return;
        };
        modal.copied_badge = false;
        if matches!(
            modal.status,
            super::file_preview::FilePreviewStatus::Image(_)
        ) {
            match code {
                KeyCode::Esc => self.file_preview = None,
                KeyCode::Char('q') if modifiers.is_empty() => self.file_preview = None,
                KeyCode::Char('c') if modifiers.is_empty() => self.copy_preview_path(),
                KeyCode::Char('o') if modifiers.is_empty() => self.open_preview_external(),
                _ => {}
            }
            self.sched.mark_dirty(Instant::now());
            return;
        }
        if matches!(
            modal.status,
            super::file_preview::FilePreviewStatus::Audio(_)
        ) {
            let now = Instant::now();
            match code {
                KeyCode::Esc => self.file_preview = None,
                KeyCode::Char('q') if modifiers.is_empty() => self.file_preview = None,
                KeyCode::Char(' ') | KeyCode::Char('p') if modifiers.is_empty() => {
                    let spawner = self.audio_player_spawner.clone();
                    if let Some(modal) = self.file_preview.as_mut()
                        && let super::file_preview::FilePreviewStatus::Audio(track) =
                            &mut modal.status
                    {
                        track.toggle_play_pause(now, &spawner);
                    }
                }
                KeyCode::Left | KeyCode::Char('h') if modifiers.is_empty() => {
                    self.seek_audio_preview(-5_000, now);
                }
                KeyCode::Right | KeyCode::Char('l') if modifiers.is_empty() => {
                    self.seek_audio_preview(5_000, now);
                }
                KeyCode::Left if modifiers == KeyModifiers::SHIFT => {
                    self.seek_audio_preview(-15_000, now);
                }
                KeyCode::Right if modifiers == KeyModifiers::SHIFT => {
                    self.seek_audio_preview(15_000, now);
                }
                KeyCode::Char('H') => self.seek_audio_preview(-15_000, now),
                KeyCode::Char('L') => self.seek_audio_preview(15_000, now),
                KeyCode::Char('0') | KeyCode::Char('r') | KeyCode::Home if modifiers.is_empty() => {
                    let spawner = self.audio_player_spawner.clone();
                    if let Some(modal) = self.file_preview.as_mut()
                        && let super::file_preview::FilePreviewStatus::Audio(track) =
                            &mut modal.status
                    {
                        track.restart(now, &spawner);
                    }
                }
                KeyCode::Char('c') if modifiers.is_empty() => self.copy_preview_path(),
                KeyCode::Char('o') if modifiers.is_empty() => self.open_preview_external(),
                _ => {}
            }
            self.sched.mark_dirty(now);
            return;
        }
        if let super::file_preview::FilePreviewStatus::Html(html) = &mut modal.status
            && html.mode == super::file_preview_html::HtmlViewMode::Gallery
        {
            match code {
                KeyCode::Esc => self.file_preview = None,
                KeyCode::Char('q') if modifiers.is_empty() => self.file_preview = None,
                KeyCode::Left
                | KeyCode::Up
                | KeyCode::PageUp
                | KeyCode::Char('h')
                | KeyCode::Char('k')
                    if modifiers.is_empty() =>
                {
                    html.step_image(-1);
                }
                KeyCode::Right
                | KeyCode::Down
                | KeyCode::PageDown
                | KeyCode::Char('l')
                | KeyCode::Char('j')
                | KeyCode::Char(' ')
                    if modifiers.is_empty() =>
                {
                    html.step_image(1);
                }
                KeyCode::Home | KeyCode::Char('g') if modifiers.is_empty() => html.select_image(0),
                KeyCode::End | KeyCode::Char('G') => {
                    let last = html.loaded.figures.len().saturating_sub(1);
                    html.select_image(last);
                }
                KeyCode::Char('t') | KeyCode::Tab if modifiers.is_empty() => {
                    html.mode = super::file_preview_html::HtmlViewMode::Reader;
                    modal.scroll = 0;
                    modal.horiz_scroll = 0;
                }
                KeyCode::Char('s') if modifiers.is_empty() => {
                    html.mode = super::file_preview_html::HtmlViewMode::Source;
                    modal.scroll = 0;
                    modal.horiz_scroll = 0;
                }
                KeyCode::Char('c') if modifiers.is_empty() => self.copy_preview_path(),
                KeyCode::Char('e') if modifiers.is_empty() => self.edit_preview_in_popup(),
                KeyCode::Char('o') if modifiers.is_empty() => self.open_html_in_browser(),
                _ => {}
            }
            self.sched.mark_dirty(Instant::now());
            return;
        }
        if modal.search_focused {
            if let Some(changed) = modal.query.handle_key(key) {
                if changed {
                    modal.recompute_matches();
                    if let Some(idx) = modal.active_match
                        && let Some(m) = modal.matches.get(idx)
                    {
                        modal.center_on_location(m.line_idx, Some(m.byte_start), body_w, viewport);
                    }
                }
                self.sched.mark_dirty(Instant::now());
                return;
            }
            match code {
                KeyCode::Esc => {
                    modal.search_focused = false;
                    modal.query.clear();
                    modal.matches.clear();
                    modal.active_match = None;
                }
                KeyCode::Enter => {
                    modal.search_focused = false;
                    if let Some(idx) = modal.active_match
                        && let Some(m) = modal.matches.get(idx)
                    {
                        modal.center_on_location(m.line_idx, Some(m.byte_start), body_w, viewport);
                    }
                }
                KeyCode::Up => modal.scroll = modal.scroll.saturating_sub(1),
                KeyCode::Down => modal.scroll = (modal.scroll + 1).min(max_scroll),
                KeyCode::PageUp => modal.scroll = modal.scroll.saturating_sub(viewport),
                KeyCode::PageDown => modal.scroll = (modal.scroll + viewport).min(max_scroll),
                _ => {}
            }
            self.sched.mark_dirty(Instant::now());
            return;
        }

        let half = (viewport / 2).max(1);
        match code {
            KeyCode::Esc => {
                if !modal.query.as_str().is_empty() {
                    modal.query.clear();
                    modal.matches.clear();
                    modal.active_match = None;
                } else {
                    self.file_preview = None;
                }
            }
            KeyCode::Char('q') if modifiers.is_empty() => self.file_preview = None,
            KeyCode::Up | KeyCode::Char('k') if modifiers.is_empty() => {
                modal.scroll = modal.scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') if modifiers.is_empty() => {
                modal.scroll = (modal.scroll + 1).min(max_scroll);
            }
            KeyCode::PageUp => modal.scroll = modal.scroll.saturating_sub(viewport),
            KeyCode::PageDown => modal.scroll = (modal.scroll + viewport).min(max_scroll),
            KeyCode::Char('u') if modifiers == KeyModifiers::CONTROL => {
                modal.scroll = modal.scroll.saturating_sub(half);
            }
            KeyCode::Char('d') if modifiers == KeyModifiers::CONTROL => {
                modal.scroll = (modal.scroll + half).min(max_scroll);
            }
            KeyCode::Home | KeyCode::Char('g') if modifiers.is_empty() => modal.scroll = 0,
            KeyCode::End | KeyCode::Char('G') => modal.scroll = max_scroll,
            KeyCode::Left | KeyCode::Char('h') if modifiers.is_empty() => {
                if !modal.wrap {
                    modal.horiz_scroll = modal.horiz_scroll.saturating_sub(4);
                }
            }
            KeyCode::Right | KeyCode::Char('l') if modifiers.is_empty() => {
                if !modal.wrap {
                    modal.horiz_scroll = modal.horiz_scroll.saturating_add(4);
                }
            }
            KeyCode::Char('0') if modifiers.is_empty() => modal.horiz_scroll = 0,
            KeyCode::Char('w') if modifiers.is_empty() => {
                modal.toggle_wrap(top_line_idx, body_w, viewport);
            }
            KeyCode::Char('n') if modifiers.is_empty() => self.step_preview_match(true),
            KeyCode::Char('N') => self.step_preview_match(false),
            KeyCode::Char('t') | KeyCode::Tab if modifiers.is_empty() => {
                if let super::file_preview::FilePreviewStatus::Html(html) = &mut modal.status {
                    let next = match html.mode {
                        super::file_preview_html::HtmlViewMode::Source => {
                            Some(super::file_preview_html::HtmlViewMode::Reader)
                        }
                        super::file_preview_html::HtmlViewMode::Reader
                            if !html.loaded.figures.is_empty() =>
                        {
                            Some(super::file_preview_html::HtmlViewMode::Gallery)
                        }
                        _ => None,
                    };
                    if let Some(next) = next {
                        html.mode = next;
                        modal.scroll = 0;
                        modal.horiz_scroll = 0;
                        modal.search_focused = false;
                        modal.query.clear();
                        modal.matches.clear();
                        modal.active_match = None;
                    }
                }
            }
            KeyCode::Char('s') if modifiers.is_empty() => {
                if let super::file_preview::FilePreviewStatus::Html(html) = &mut modal.status {
                    html.mode = match html.mode {
                        super::file_preview_html::HtmlViewMode::Source => {
                            if !html.loaded.figures.is_empty() {
                                super::file_preview_html::HtmlViewMode::Gallery
                            } else {
                                super::file_preview_html::HtmlViewMode::Reader
                            }
                        }
                        super::file_preview_html::HtmlViewMode::Reader
                        | super::file_preview_html::HtmlViewMode::Gallery => {
                            super::file_preview_html::HtmlViewMode::Source
                        }
                    };
                    modal.scroll = 0;
                    modal.horiz_scroll = 0;
                    modal.search_focused = false;
                    modal.query.clear();
                    modal.matches.clear();
                    modal.active_match = None;
                }
            }
            KeyCode::Char('c') if modifiers.is_empty() => self.copy_preview_path(),
            KeyCode::Char('e') if modifiers.is_empty() => self.edit_preview_in_popup(),
            KeyCode::Char('o') if modifiers.is_empty() => self.open_html_in_browser(),
            _ if character == Some('/') => modal.search_focused = true,
            _ => {}
        }
        self.sched.mark_dirty(Instant::now());
    }

    pub(super) fn insert_file_preview_text(&mut self, text: &str) -> bool {
        let viewport = self.file_preview_hits.viewport_rows.max(1);
        let body_w = self.preview_body_width();
        let Some(modal) = self.file_preview.as_mut() else {
            return false;
        };
        if modal.search_focused && modal.query.insert(text) {
            modal.recompute_matches();
            if let Some(idx) = modal.active_match
                && let Some(m) = modal.matches.get(idx)
            {
                modal.center_on_location(m.line_idx, Some(m.byte_start), body_w, viewport);
            }
        }
        true
    }

    pub(super) fn handle_file_preview_mouse(&mut self, mouse: MouseInput) {
        let contains = |rect: Rect| rect.contains(Position::new(mouse.col, mouse.row));
        let max_scroll = self.file_preview_hits.max_scroll;
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                if let Some(modal) = self.file_preview.as_mut() {
                    if let super::file_preview::FilePreviewStatus::Html(html) = &mut modal.status
                        && html.mode == super::file_preview_html::HtmlViewMode::Gallery
                    {
                        html.step_image(-1);
                    } else {
                        modal.scroll = modal.scroll.saturating_sub(3);
                    }
                }
            }
            MouseEventKind::ScrollDown => {
                if let Some(modal) = self.file_preview.as_mut() {
                    if let super::file_preview::FilePreviewStatus::Html(html) = &mut modal.status
                        && html.mode == super::file_preview_html::HtmlViewMode::Gallery
                    {
                        html.step_image(1);
                    } else {
                        modal.scroll = (modal.scroll + 3).min(max_scroll);
                    }
                }
            }
            MouseEventKind::ScrollLeft => {
                if let Some(modal) = self.file_preview.as_mut()
                    && !modal.wrap
                {
                    modal.horiz_scroll = modal.horiz_scroll.saturating_sub(4);
                }
            }
            MouseEventKind::ScrollRight => {
                if let Some(modal) = self.file_preview.as_mut()
                    && !modal.wrap
                {
                    modal.horiz_scroll = modal.horiz_scroll.saturating_add(4);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if contains(self.file_preview_hits.audio_seek_bar) {
                    let bar = self.file_preview_hits.audio_seek_bar;
                    let rel = u64::from(mouse.col.saturating_sub(bar.x));
                    let span = u64::from(bar.width.saturating_sub(1).max(1));
                    let now = Instant::now();
                    let spawner = self.audio_player_spawner.clone();
                    if let Some(modal) = self.file_preview.as_mut()
                        && let super::file_preview::FilePreviewStatus::Audio(track) =
                            &mut modal.status
                    {
                        let target_ms = (u128::from(track.loaded.duration_ms) * u128::from(rel)
                            / u128::from(span)) as u64;
                        track.seek_to(target_ms, now, &spawner);
                    }
                } else if contains(self.file_preview_hits.scrollbar) {
                    if let Some(metrics) = self.file_preview_hits.metrics {
                        self.file_preview_scroll_grab =
                            crate::chrome::scroll::scrollbar_thumb_grab_offset(
                                metrics,
                                self.file_preview_hits.scrollbar,
                                mouse.row,
                            );
                        if self.file_preview_scroll_grab.is_none()
                            && let Some(modal) = self.file_preview.as_mut()
                        {
                            let offset = crate::chrome::scroll::scrollbar_offset_from_row(
                                metrics,
                                self.file_preview_hits.scrollbar,
                                mouse.row,
                            );
                            modal.scroll = metrics.max_offset_from_bottom.saturating_sub(offset);
                        }
                    }
                } else if contains(self.file_preview_hits.cancel) {
                    if let Some(modal) = self.file_preview.as_mut()
                        && modal.search_focused
                    {
                        modal.search_focused = false;
                        modal.query.clear();
                        modal.matches.clear();
                        modal.active_match = None;
                    } else {
                        self.file_preview = None;
                    }
                } else if !contains(self.file_preview_hits.area) {
                    self.file_preview = None;
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let (Some(grab), Some(metrics), Some(modal)) = (
                    self.file_preview_scroll_grab,
                    self.file_preview_hits.metrics,
                    self.file_preview.as_mut(),
                ) {
                    let offset = crate::chrome::scroll::scrollbar_offset_from_drag_row(
                        metrics,
                        self.file_preview_hits.scrollbar,
                        mouse.row,
                        grab,
                    );
                    modal.scroll = metrics.max_offset_from_bottom.saturating_sub(offset);
                }
            }
            MouseEventKind::Up(MouseButton::Left) => self.file_preview_scroll_grab = None,
            _ => {}
        }
    }

    fn preview_body_width(&self) -> u16 {
        if self.file_preview_hits.body.width > 0 {
            self.file_preview_hits.body.width
        } else {
            crate::chrome::file_preview::preview_body_size(Rect::new(
                0,
                0,
                self.area.0,
                self.area.1,
            ))
            .0
        }
    }

    fn step_preview_match(&mut self, forward: bool) {
        let viewport = self.file_preview_hits.viewport_rows.max(1);
        let body_w = self.preview_body_width();
        let Some(modal) = self.file_preview.as_mut() else {
            return;
        };
        if modal.matches.is_empty() {
            return;
        }
        let len = modal.matches.len();
        let next = match modal.active_match {
            Some(cur) if forward => (cur + 1) % len,
            Some(cur) => (cur + len - 1) % len,
            None => 0,
        };
        modal.active_match = Some(next);
        let m = modal.matches[next];
        modal.center_on_location(m.line_idx, Some(m.byte_start), body_w, viewport);
    }

    fn seek_audio_preview(&mut self, delta_ms: i64, now: Instant) {
        let spawner = self.audio_player_spawner.clone();
        if let Some(modal) = self.file_preview.as_mut()
            && let super::file_preview::FilePreviewStatus::Audio(track) = &mut modal.status
        {
            track.seek_by(delta_ms, now, &spawner);
        }
    }
}
