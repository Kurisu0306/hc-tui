//! HTML Quick Preview types, lazy single-slide image decode cache, and
//! private `0600` temporary HTML file handle for remote host browser launch.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::file_preview_image::{LoadedImage, decode_image_bytes};

static NEXT_HTML_TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// RAII handle for a private (`0600`) temporary `.html` file materialized for
/// host browser launch on remote HTML files.
#[derive(Debug)]
pub(crate) struct TempHtmlFile {
    path: PathBuf,
}

impl TempHtmlFile {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHtmlFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Writes `bytes` into a unique `0600` temporary `.html` file under `temp_dir()`.
pub(crate) fn write_private_temp_html(bytes: &[u8]) -> Result<TempHtmlFile, String> {
    let dir = std::env::temp_dir();
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = NEXT_HTML_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("hc-tui-preview-{pid}-{seq}.html"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(format!("Failed to write temporary HTML file: {err}"));
                }
                return Ok(TempHtmlFile { path });
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("Failed to create temporary HTML file: {err}")),
        }
    }
    Err("Failed to allocate unique temporary HTML file".into())
}

/// One extracted image entry in an HTML report, kept in compressed form until viewed.
#[derive(Clone)]
pub(crate) struct HtmlFigure {
    pub section_heading: String,
    pub section_note: String,
    pub caption: String,
    pub encoded_bytes: Vec<u8>,
}

impl std::fmt::Debug for HtmlFigure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HtmlFigure")
            .field("section_heading", &self.section_heading)
            .field("caption", &self.caption)
            .field("bytes", &self.encoded_bytes.len())
            .finish()
    }
}

/// Parsed HTML document plus compressed gallery figures and raw bytes for browser launch.
#[derive(Debug, Clone)]
pub(crate) struct LoadedHtml {
    pub title: String,
    pub file_bytes: usize,
    pub reader_lines: Vec<String>,
    pub source_lines: Vec<String>,
    pub source_total_lines: usize,
    pub source_truncated: bool,
    pub figures: Vec<HtmlFigure>,
    pub initial_image: Option<LoadedImage>,
    pub raw_html: Arc<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HtmlViewMode {
    Gallery,
    Reader,
    Source,
}

/// Live UI state for an HTML Quick Preview modal.
pub(crate) struct HtmlPreviewState {
    pub loaded: LoadedHtml,
    pub mode: HtmlViewMode,
    pub image_idx: usize,
    decoded_cache: Option<(usize, LoadedImage)>,
    pub decode_error: Option<String>,
}

impl HtmlPreviewState {
    pub(crate) fn new(mut loaded: LoadedHtml) -> Self {
        let initial = loaded.initial_image.take();
        let mode = if !loaded.figures.is_empty() {
            HtmlViewMode::Gallery
        } else {
            HtmlViewMode::Reader
        };
        let mut state = Self {
            loaded,
            mode,
            image_idx: 0,
            decoded_cache: initial.map(|img| (0, img)),
            decode_error: None,
        };
        if state.mode == HtmlViewMode::Gallery && state.decoded_cache.is_none() {
            state.ensure_active_decoded();
        }
        state
    }

    pub(crate) fn active_figure(&self) -> Option<&HtmlFigure> {
        self.loaded.figures.get(self.image_idx)
    }

    pub(crate) fn active_image(&self) -> Option<&LoadedImage> {
        self.decoded_cache
            .as_ref()
            .filter(|(idx, _)| *idx == self.image_idx)
            .map(|(_, img)| img)
    }

    pub(crate) fn select_image(&mut self, next: usize) {
        if self.loaded.figures.is_empty() {
            return;
        }
        let clamped = next.min(self.loaded.figures.len() - 1);
        if clamped != self.image_idx || self.active_image().is_none() {
            self.image_idx = clamped;
            self.ensure_active_decoded();
        }
    }

    pub(crate) fn step_image(&mut self, delta: isize) {
        if self.loaded.figures.is_empty() {
            return;
        }
        let next = self
            .image_idx
            .saturating_add_signed(delta)
            .min(self.loaded.figures.len() - 1);
        self.select_image(next);
    }

    pub(crate) fn active_text_lines(&self) -> Option<(usize, &[String], bool)> {
        match self.mode {
            HtmlViewMode::Gallery => None,
            HtmlViewMode::Reader => Some((
                self.loaded.reader_lines.len(),
                &self.loaded.reader_lines,
                false,
            )),
            HtmlViewMode::Source => Some((
                self.loaded.source_total_lines,
                &self.loaded.source_lines,
                self.loaded.source_truncated,
            )),
        }
    }

    fn ensure_active_decoded(&mut self) {
        if self
            .decoded_cache
            .as_ref()
            .is_some_and(|(idx, _)| *idx == self.image_idx)
        {
            return;
        }
        let Some(fig) = self.loaded.figures.get(self.image_idx) else {
            self.decoded_cache = None;
            self.decode_error = None;
            return;
        };
        match decode_image_bytes(&fig.encoded_bytes, fig.encoded_bytes.len()) {
            Ok(img) => {
                self.decoded_cache = Some((self.image_idx, img));
                self.decode_error = None;
            }
            Err(err) => {
                self.decoded_cache = None;
                self.decode_error = Some(err);
            }
        }
    }
}
