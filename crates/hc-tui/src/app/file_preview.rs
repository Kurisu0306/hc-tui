//! Quick Preview modal controller: state, async fetch lifecycle, rendering,
//! keyboard navigation/search, and mouse interaction (hc-tui only).

use std::time::Instant;

use hc_proto::watch::OpenRpc;
use ratatui::layout::Rect;

use super::App;
use super::file_preview_html::{HtmlPreviewState, HtmlViewMode};
use super::file_preview_image::LoadedImage;
use super::file_preview_player::AudioPreviewState;
use super::file_preview_worker::{self, PreviewContent, ReadRequest, ReadResponse};
use crate::chrome::file_preview::{
    FilePreviewView, FilePreviewViewStatus, PreviewAudioView, PreviewHtmlMode, PreviewHtmlView,
    PreviewImageView, SearchMatch, preview_body_size, wrap,
};
use crate::chrome::text_editor::TextEditor;
use crate::config::FileLinkAction;
use crate::file_links::{FileLink, display_path_with_home, resolve_path};

/// Synthetic pane key used by `HostGraphics` to track the modal's Kitty image
/// separately from tiled terminal panes.
pub(super) const PREVIEW_GRAPHICS_PANE: &str = "\0file-preview";

/// Hover feedback shown on the bottom row while holding `Ctrl`/`Super` over a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinkHover {
    pub label: String,
    pub hint: &'static str,
}

pub(super) enum FilePreviewStatus {
    Loading,
    Error(String),
    Ready {
        first_line: usize,
        total_lines: usize,
        lines: Vec<String>,
        truncated: bool,
    },
    Image(LoadedImage),
    Audio(AudioPreviewState),
    Html(Box<HtmlPreviewState>),
}

pub(super) struct FilePreviewModal {
    pub seq: u64,
    pub machine: Option<String>,
    pub raw_path: String,
    pub resolved_path: String,
    pub cwd: Option<String>,
    pub home: Option<String>,
    pub link: FileLink,
    pub status: FilePreviewStatus,
    pub scroll: usize,
    pub horiz_scroll: usize,
    pub wrap: bool,
    pub search_focused: bool,
    pub query: TextEditor,
    pub matches: Vec<SearchMatch>,
    pub active_match: Option<usize>,
    pub pending_center_target: bool,
    pub copied_badge: bool,
}

impl FilePreviewModal {
    fn display_path(&self) -> String {
        display_path_with_home(&self.resolved_path, self.home.as_deref())
    }

    pub(super) fn text_window(&self) -> Option<(usize, usize, &[String])> {
        match &self.status {
            FilePreviewStatus::Ready {
                first_line,
                total_lines,
                lines,
                ..
            } => Some((*first_line, *total_lines, lines)),
            FilePreviewStatus::Html(html) => {
                let (total_lines, lines, _) = html.active_text_lines()?;
                Some((1, total_lines, lines))
            }
            _ => None,
        }
    }

    pub(super) fn recompute_matches(&mut self) {
        self.matches.clear();
        self.active_match = None;
        let needle = self.query.as_str().to_lowercase();
        if needle.is_empty() {
            return;
        }
        let Some((_, _, lines)) = self.text_window() else {
            return;
        };
        let mut matches = Vec::new();
        for (line_idx, line) in lines.iter().enumerate() {
            let lower = line.to_lowercase();
            let mut from = 0usize;
            while from < lower.len() {
                let Some(rel) = lower[from..].find(&needle) else {
                    break;
                };
                let start = from + rel;
                let end = start + needle.len();
                if line.is_char_boundary(start) && line.is_char_boundary(end) {
                    matches.push(SearchMatch {
                        line_idx,
                        byte_start: start,
                        byte_end: end,
                    });
                }
                from = end.max(start + 1);
            }
        }
        self.matches = matches;
        if !self.matches.is_empty() {
            let idx = self
                .matches
                .iter()
                .position(|m| m.line_idx >= self.top_line_hint())
                .unwrap_or(0);
            self.active_match = Some(idx);
        }
    }

    fn top_line_hint(&self) -> usize {
        if self.wrap { 0 } else { self.scroll }
    }

    pub(super) fn center_on_location(
        &mut self,
        line_idx: usize,
        byte_offset: Option<usize>,
        body_width: u16,
        viewport_rows: usize,
    ) {
        let Some((first_line, total_lines, lines)) = self.text_window() else {
            return;
        };
        let rows = viewport_rows.max(1);
        let next_scroll = if self.wrap {
            let (target_row, total_rows) = wrap::visual_row_for_location(
                lines,
                first_line,
                total_lines,
                line_idx,
                byte_offset,
                body_width,
                rows,
            );
            let max_scroll = total_rows.saturating_sub(rows);
            target_row.saturating_sub(rows / 3).min(max_scroll)
        } else {
            let max_scroll = lines.len().saturating_sub(rows);
            line_idx.saturating_sub(rows / 3).min(max_scroll)
        };
        self.scroll = next_scroll;
    }

    pub(super) fn toggle_wrap(
        &mut self,
        top_line_idx: usize,
        body_width: u16,
        viewport_rows: usize,
    ) {
        self.wrap = !self.wrap;
        self.horiz_scroll = 0;
        let Some((first_line, total_lines, lines)) = self.text_window() else {
            self.scroll = 0;
            return;
        };
        let rows = viewport_rows.max(1);
        let next_scroll = if self.wrap {
            let (target_row, total_rows) = wrap::visual_row_for_location(
                lines,
                first_line,
                total_lines,
                top_line_idx,
                None,
                body_width,
                rows,
            );
            let max_scroll = total_rows.saturating_sub(rows);
            target_row.min(max_scroll)
        } else {
            let max_scroll = lines.len().saturating_sub(rows);
            top_line_idx.min(max_scroll)
        };
        self.scroll = next_scroll;
    }
}

impl App {
    pub fn set_remote_core_target(&mut self, target: Option<String>) {
        self.remote_core_target = target;
    }

    pub(super) fn start_file_preview_worker(&mut self, open: OpenRpc) {
        if let Some(task) = self.file_preview_task.take() {
            task.abort();
        }
        let requests = self.file_preview_req_rx.take().unwrap_or_else(|| {
            let (tx, rx) = tokio::sync::mpsc::channel(8);
            self.file_preview_tx = tx;
            rx
        });
        self.file_preview_task = Some(file_preview_worker::spawn_worker(
            Some(open),
            requests,
            self.file_preview_res_tx.clone(),
        ));
    }

    fn ensure_file_preview_worker(&mut self) {
        if self.file_preview_task.is_none()
            && tokio::runtime::Handle::try_current().is_ok()
            && let Some(requests) = self.file_preview_req_rx.take()
        {
            self.file_preview_task = Some(file_preview_worker::spawn_worker(
                None,
                requests,
                self.file_preview_res_tx.clone(),
            ));
        }
    }

    /// Dispatches `Ctrl+Click` / `Super+Click` on a resolved file link from `pane_id`.
    pub(super) fn activate_file_link(&mut self, pane_id: &str, link: FileLink) {
        self.link_hover = None;
        let machine = crate::project::machine_of(pane_id).map(str::to_owned);
        let cwd = self
            .view
            .inventory
            .get(pane_id)
            .and_then(crate::workspace_branch::folder)
            .map(str::to_owned);
        let local_home = (!self.image_paste_remote && machine.is_none())
            .then(|| self.branch.home.clone())
            .flatten();

        match self.shell.file_link_action {
            FileLinkAction::Editor
                if !crate::file_links::is_image_path(&link.path)
                    && !crate::file_links::is_audio_path(&link.path) =>
            {
                let resolved = resolve_path(&link.path, cwd.as_deref(), local_home.as_deref());
                self.open_file_in_editor_popup(machine, resolved, cwd, link.line);
            }
            FileLinkAction::External => {
                let resolved = resolve_path(&link.path, cwd.as_deref(), local_home.as_deref());
                if !self.try_open_file_external(
                    machine.as_deref(),
                    &resolved,
                    link.line,
                    link.end_line,
                    link.column,
                    false,
                ) {
                    self.open_file_preview(machine, cwd, local_home, link);
                }
            }
            FileLinkAction::Preview | FileLinkAction::Editor => {
                self.open_file_preview(machine, cwd, local_home, link);
            }
        }
    }

    fn open_file_preview(
        &mut self,
        machine: Option<String>,
        cwd: Option<String>,
        local_home: Option<String>,
        link: FileLink,
    ) {
        self.ensure_file_preview_worker();
        self.file_preview_seq = self.file_preview_seq.wrapping_add(1);
        let seq = self.file_preview_seq;
        let initial_resolved = resolve_path(&link.path, cwd.as_deref(), local_home.as_deref());
        let local_fallback = !self.image_paste_remote && machine.is_none();
        let req = ReadRequest {
            seq,
            machine: machine.clone(),
            raw_path: link.path.clone(),
            cwd: cwd.clone(),
            local_home: local_home.clone(),
            local_fallback,
            target_line: link.line,
        };
        self.file_preview = Some(FilePreviewModal {
            seq,
            machine,
            raw_path: link.path.clone(),
            resolved_path: initial_resolved,
            cwd,
            home: local_home,
            link,
            status: FilePreviewStatus::Loading,
            scroll: 0,
            horiz_scroll: 0,
            wrap: true,
            search_focused: false,
            query: TextEditor::default(),
            matches: Vec::new(),
            active_match: None,
            pending_center_target: true,
            copied_badge: false,
        });
        self.file_preview_scroll_grab = None;
        let _ = self.file_preview_tx.try_send(req);
        self.sched.mark_dirty(Instant::now());
    }

    pub(super) fn on_file_preview_response(&mut self, resp: ReadResponse) {
        let Some(modal) = self.file_preview.as_mut() else {
            return;
        };
        if modal.seq != resp.seq {
            return;
        }
        match resp.result {
            Ok(loaded) => {
                modal.resolved_path = loaded.resolved_path;
                if loaded.home.is_some() {
                    modal.home = loaded.home;
                }
                match loaded.content {
                    PreviewContent::Text {
                        first_line,
                        total_lines,
                        lines,
                        truncated,
                    } => {
                        modal.status = FilePreviewStatus::Ready {
                            first_line,
                            total_lines,
                            lines,
                            truncated,
                        };
                        modal.recompute_matches();
                        let (body_w, est_rows) =
                            preview_body_size(Rect::new(0, 0, self.area.0, self.area.1));
                        if let Some(target) = modal.link.line {
                            modal.center_on_location(
                                (target as usize).saturating_sub(first_line),
                                None,
                                body_w,
                                est_rows,
                            );
                        }
                        modal.pending_center_target = modal.link.line.is_some();
                    }
                    PreviewContent::Image(image) => {
                        modal.status = FilePreviewStatus::Image(image);
                        modal.pending_center_target = false;
                        modal.search_focused = false;
                        modal.query.clear();
                        modal.matches.clear();
                        modal.active_match = None;
                    }
                    PreviewContent::Audio(audio) => {
                        let mut state = AudioPreviewState::new(audio);
                        state.play(Instant::now(), &self.audio_player_spawner);
                        modal.status = FilePreviewStatus::Audio(state);
                        modal.pending_center_target = false;
                        modal.search_focused = false;
                        modal.query.clear();
                        modal.matches.clear();
                        modal.active_match = None;
                    }
                    PreviewContent::Html(loaded) => {
                        modal.status =
                            FilePreviewStatus::Html(Box::new(HtmlPreviewState::new(*loaded)));
                        modal.pending_center_target = false;
                        modal.search_focused = false;
                        modal.query.clear();
                        modal.matches.clear();
                        modal.active_match = None;
                        modal.scroll = 0;
                        modal.horiz_scroll = 0;
                    }
                }
            }
            Err(err) => {
                modal.resolved_path = err.resolved_path;
                if err.home.is_some() {
                    modal.home = err.home;
                }
                modal.status = FilePreviewStatus::Error(err.message);
                modal.pending_center_target = false;
            }
        }
        self.sched.mark_dirty(Instant::now());
    }

    /// Next animation/liveness tick while an audio preview is actively playing.
    pub(super) fn audio_preview_deadline(&self) -> Option<Instant> {
        self.file_preview
            .as_ref()
            .and_then(|modal| match &modal.status {
                FilePreviewStatus::Audio(track) => track.next_tick(),
                _ => None,
            })
    }

    /// Advances active audio preview playback state and schedules redraws.
    pub(super) fn tick_audio_preview(&mut self, now: Instant) -> bool {
        let Some(modal) = self.file_preview.as_mut() else {
            return false;
        };
        let FilePreviewStatus::Audio(track) = &mut modal.status else {
            return false;
        };
        if track.next_tick().is_some_and(|due| now >= due) {
            track.tick(now)
        } else {
            false
        }
    }

    pub(super) fn render_file_preview(&mut self, buf: &mut ratatui::buffer::Buffer) -> bool {
        let has_opener = !self.shell.file_link_opener.is_empty();
        // Kitty rendering needs the positive probe too, not just the
        // setting: on a host without graphics support the modal falls
        // back to half-blocks instead of an invisible image.
        let use_kitty_graphics = self.host_graphics_enabled();
        let Some(modal) = self.file_preview.as_mut() else {
            self.file_preview_hits = Default::default();
            return false;
        };
        if modal.pending_center_target
            && let FilePreviewStatus::Ready { first_line, .. } = &modal.status
            && let Some(target) = modal.link.line
        {
            let (body_w, rows) = preview_body_size(buf.area);
            modal.center_on_location(
                (target as usize).saturating_sub(*first_line),
                None,
                body_w,
                rows,
            );
            modal.pending_center_target = false;
        }
        let display_path = modal.display_path();
        let location = modal.link.header_location();
        let status = match &modal.status {
            FilePreviewStatus::Loading => FilePreviewViewStatus::Loading,
            FilePreviewStatus::Error(msg) => FilePreviewViewStatus::Error(msg),
            FilePreviewStatus::Ready {
                first_line,
                total_lines,
                lines,
                truncated,
            } => FilePreviewViewStatus::Ready {
                first_line: *first_line,
                total_lines: *total_lines,
                lines,
                truncated: *truncated,
            },
            FilePreviewStatus::Image(img) => FilePreviewViewStatus::Image(PreviewImageView {
                format_label: img.format_label,
                orig_width: img.orig_width,
                orig_height: img.orig_height,
                width: img.width,
                height: img.height,
                file_bytes: img.file_bytes,
                rgba: &img.rgba,
                use_kitty_graphics,
            }),
            FilePreviewStatus::Audio(track) => {
                let now = Instant::now();
                FilePreviewViewStatus::Audio(PreviewAudioView {
                    format_label: track.loaded.format_label,
                    sample_rate: track.loaded.sample_rate,
                    channels: track.loaded.channels,
                    duration_ms: track.loaded.duration_ms,
                    position_ms: track.position_ms(now),
                    file_bytes: track.loaded.file_bytes,
                    waveform: &track.loaded.waveform,
                    playing: track.is_playing(),
                    finished: track.is_finished(),
                    playback_error: track.playback_error.as_deref(),
                })
            }
            FilePreviewStatus::Html(html) => {
                let mode = match html.mode {
                    HtmlViewMode::Gallery => PreviewHtmlMode::Gallery,
                    HtmlViewMode::Reader => PreviewHtmlMode::Reader,
                    HtmlViewMode::Source => PreviewHtmlMode::Source,
                };
                let fig = html.active_figure();
                let active_image = html.active_image().map(|img| PreviewImageView {
                    format_label: img.format_label,
                    orig_width: img.orig_width,
                    orig_height: img.orig_height,
                    width: img.width,
                    height: img.height,
                    file_bytes: img.file_bytes,
                    rgba: &img.rgba,
                    use_kitty_graphics,
                });
                let (total_lines, lines, truncated) =
                    html.active_text_lines().unwrap_or((0, &[], false));
                FilePreviewViewStatus::Html(Box::new(PreviewHtmlView {
                    title: &html.loaded.title,
                    file_bytes: html.loaded.file_bytes,
                    mode,
                    image_idx: html.image_idx,
                    image_count: html.loaded.figures.len(),
                    section_heading: fig.map_or("", |f| f.section_heading.as_str()),
                    section_note: fig.map_or("", |f| f.section_note.as_str()),
                    caption: fig.map_or("", |f| f.caption.as_str()),
                    active_image,
                    decode_error: html.decode_error.as_deref(),
                    lines,
                    total_lines,
                    truncated,
                }))
            }
        };
        let target_start = modal.link.line.map(|n| n as usize);
        let target_end = modal.link.end_line.map(|n| n as usize).or(target_start);
        let view = FilePreviewView {
            machine: modal.machine.as_deref(),
            display_path: &display_path,
            location: &location,
            status,
            target_start,
            target_end,
            scroll: modal.scroll,
            horiz_scroll: modal.horiz_scroll,
            wrap: modal.wrap,
            search_focused: modal.search_focused,
            query: &modal.query,
            matches: &modal.matches,
            active_match: modal.active_match,
            has_external_opener: has_opener,
            copied_badge: modal.copied_badge,
        };
        for cell in &mut buf.content {
            cell.modifier =
                ratatui::style::Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        crate::chrome::popup_frame::dim_backdrop(
            buf,
            &self.shell.palette,
            self.shell.popup_backdrop,
            None,
        );
        self.file_preview_hits = crate::chrome::file_preview::render(
            buf,
            &view,
            &self.shell.palette,
            self.shell.popup_shadow,
        )
        .unwrap_or_default();
        if let Some(modal) = self.file_preview.as_mut() {
            modal.scroll = modal.scroll.min(self.file_preview_hits.max_scroll);
        }
        if let Some(cursor) = self.file_preview_hits.cursor.as_ref() {
            self.want_cursor = super::draw::CursorWish {
                pos: cursor.visible.then_some((cursor.x, cursor.y)),
                anchor: Some((cursor.x, cursor.y)),
                shape: hc_vt::CursorShape::Default,
                blinking: true,
            };
        } else {
            self.want_cursor.pos = None;
            self.want_cursor.anchor = None;
        }
        true
    }
}
