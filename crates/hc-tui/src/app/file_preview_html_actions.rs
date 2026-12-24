//! HTML Quick Preview host browser launch (`o`): honors a compatible
//! `[ui] file_link_opener` or falls back zero-config to `xdg-open` / `open`,
//! materializing remote HTML into a private `0600` temp file with RAII cleanup.

use super::App;
use super::file_preview::FilePreviewStatus;
use super::file_preview_html::write_private_temp_html;
use crate::file_links::opener_supports_remote;

/// Maximum temporary HTML files kept alive on `App` while the host browser reads them.
const MAX_TEMP_HTML_FILES: usize = 16;

impl App {
    /// Opens an HTML Quick Preview target in the user's configured external
    /// opener (if compatible) or falls back zero-config to the host system
    /// browser (`xdg-open` / `open`), materializing remote HTML to a private
    /// `0600` local temporary file first.
    pub(super) fn open_html_in_browser(&mut self) {
        let Some(modal) = self.file_preview.as_ref() else {
            return;
        };
        let FilePreviewStatus::Html(html) = &modal.status else {
            self.open_preview_external();
            return;
        };
        let machine = modal.machine.clone();
        let resolved = modal.resolved_path.clone();
        let is_remote = machine.is_some() || self.image_paste_remote;

        let configured = !self.shell.file_link_opener.is_empty()
            && !self.shell.file_link_opener[0].trim().is_empty();
        if configured && (!is_remote || opener_supports_remote(&self.shell.file_link_opener)) {
            self.open_preview_external();
            return;
        }

        let target_path = if is_remote {
            match write_private_temp_html(&html.loaded.raw_html) {
                Ok(temp) => {
                    let path = temp.path().to_string_lossy().into_owned();
                    if self.preview_temp_files.len() >= MAX_TEMP_HTML_FILES {
                        self.preview_temp_files.remove(0);
                    }
                    self.preview_temp_files.push(temp);
                    path
                }
                Err(err) => {
                    self.show_notice("Open browser failed", &err);
                    return;
                }
            }
        } else {
            resolved
        };

        #[cfg(target_os = "macos")]
        let launcher = "open";
        #[cfg(not(target_os = "macos"))]
        let launcher = "xdg-open";

        let argv = vec![launcher.to_owned(), target_path];
        if let Err(err) = (self.open_external)(&argv) {
            self.show_notice("Open browser failed", &err);
        }
    }
}
