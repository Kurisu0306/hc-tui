//! File-preview modal actions (`e` edit in popup, `c` copy path, `o` external
//! opener) and zero-overhead `Ctrl+Hover` link hint tracking.

use std::collections::BTreeMap;
use std::time::Instant;

use hc_vt::Mods;
use ratatui::layout::Position;

use super::App;
use super::creation::program_env;
use super::file_preview::{FilePreviewStatus, LinkHover};
use super::input::{MouseEventKind, MouseInput};
use super::popup::{POPUP_LABEL, PopupPending};
use crate::config::FileLinkAction;
use crate::file_links::{
    ResolvedLink, expand_opener_argv, opener_supports_remote, resolve_pane_link,
};
use crate::operations::Action;
use crate::popup_size::{PopupSize, resolve_popup_geometry};

/// Launches `$VISUAL` / `$EDITOR` (or a terminal fallback) on the target
/// machine at `$2` (optional 1-based line) for file `$1`, expanding `~`/`$HOME`
/// and `$PWD`/relative paths relative to `$3` (`cwd`) without shell interpolation.
pub(super) const EDITOR_SCRIPT: &str = r#"file="$1"; line="$2"; cwd="$3"
case "$file" in
  "~") [ -n "$HOME" ] && file="$HOME" ;;
  "~/"*) [ -n "$HOME" ] && file="${HOME%/}${file#?}" ;;
  '$HOME') [ -n "$HOME" ] && file="$HOME" ;;
  '$HOME/'*) [ -n "$HOME" ] && file="${HOME%/}/${file#\$HOME/}" ;;
  '$PWD') [ -n "$cwd" ] && file="$cwd" ;;
  '$PWD/'*) [ -n "$cwd" ] && file="${cwd%/}/${file#\$PWD/}" ;;
esac
case "$file" in
  /*|'~'|'~/'*|'$HOME'|'$HOME/'*) ;;
  *) [ -n "$cwd" ] && file="${cwd%/}/$file" ;;
esac
ed="${VISUAL:-${EDITOR:-}}"
if [ -z "$ed" ]; then
  for cand in nvim vim vi nano less; do
    if command -v "$cand" >/dev/null 2>&1; then ed="$cand"; break; fi
  done
fi
[ -n "$ed" ] || { printf 'No editor found ($VISUAL/$EDITOR/nvim/vim/vi/nano/less)\n'; read -r _; exit 1; }
set -- $ed
prog="$1"; shift
base="${prog##*/}"
if [ -n "$line" ]; then
  case "$base" in
    vi|vim|nvim|nano|emacs|emacsclient|kak|micro|joe) exec "$prog" "$@" "+$line" -- "$file" ;;
    hx|helix) exec "$prog" "$@" "$file:$line" ;;
    less) exec "$prog" "$@" "+${line}G" -- "$file" ;;
    code|code-insiders|codium|cursor|zed|subl) exec "$prog" "$@" --goto "$file:$line" ;;
    *) exec "$prog" "$@" "$file" ;;
  esac
else
  exec "$prog" "$@" "$file"
fi"#;

impl App {
    pub(super) fn copy_preview_path(&mut self) {
        let Some(modal) = self.file_preview.as_mut() else {
            return;
        };
        let target = format!("{}{}", modal.resolved_path, modal.link.location_suffix());
        modal.copied_badge = true;
        let sequence = crate::selection::osc52_sequence(target.as_bytes());
        let _ = (self.host_control)(sequence.as_bytes());
        self.show_copy_feedback(Instant::now());
    }

    pub(super) fn edit_preview_in_popup(&mut self) {
        let top_line_idx = self.file_preview_hits.top_line_idx;
        let Some(modal) = self.file_preview.take() else {
            return;
        };
        let line = modal.link.line.or_else(|| match &modal.status {
            FilePreviewStatus::Ready { first_line, .. } => {
                u32::try_from(first_line.saturating_add(modal.scroll)).ok()
            }
            FilePreviewStatus::Html(html)
                if html.mode == super::file_preview_html::HtmlViewMode::Source =>
            {
                u32::try_from(1usize.saturating_add(top_line_idx)).ok()
            }
            _ => None,
        });
        let path = if modal.resolved_path.is_empty() {
            modal.raw_path
        } else {
            modal.resolved_path
        };
        self.open_file_in_editor_popup(modal.machine, path, modal.cwd, line);
    }

    pub(super) fn open_file_in_editor_popup(
        &mut self,
        machine: Option<String>,
        path: String,
        cwd: Option<String>,
        line: Option<u32>,
    ) {
        if self
            .popup_pending
            .as_ref()
            .is_some_and(|pending| pending.persistent)
        {
            self.show_notice(
                "Editor unavailable",
                "A persistent popup is currently opening",
            );
            return;
        }
        if self.popup.is_some() || self.popup_pending.is_some() {
            self.dismiss_popup();
        }
        let width = Some(PopupSize::Percent(90));
        let height = Some(PopupSize::Percent(90));
        let geometry = resolve_popup_geometry(width, height, self.frame_area());
        let mut params = hc_proto::terminal::RunParams {
            argv: vec![
                "sh".into(),
                "-c".into(),
                EDITOR_SCRIPT.into(),
                "sh".into(),
                path,
                line.map(|n| n.to_string()).unwrap_or_default(),
                cwd.clone().unwrap_or_default(),
            ],
            cwd,
            on: machine,
            rm: true,
            keep: false,
            no_notify: true,
            no_parent: true,
            env: {
                let mut env = program_env();
                env.extend(self.focused_command_env());
                env
            },
            labels: BTreeMap::from([(POPUP_LABEL.into(), "1".into())]),
            display: self.host_facts.display(),
            ..Default::default()
        };
        if let Some(geometry) = geometry {
            params.size = Some(hc_proto::terminal::InitialSize {
                cols: geometry.terminal_cols,
                rows: geometry.terminal_rows,
            });
        }
        self.popup_pending = Some(PopupPending {
            width,
            height,
            persistent: false,
            owner: String::new(),
            command: String::new(),
        });
        if !self.try_submit_action(Action::RunPopup { params }) {
            self.popup_pending = None;
        }
    }

    pub(super) fn open_preview_external(&mut self) {
        let Some(modal) = self.file_preview.as_ref() else {
            return;
        };
        let machine = modal.machine.clone();
        let resolved = modal.resolved_path.clone();
        let line = modal.link.line;
        let end_line = modal.link.end_line;
        let column = modal.link.column;
        let _ = self.try_open_file_external(
            machine.as_deref(),
            &resolved,
            line,
            end_line,
            column,
            true,
        );
    }

    pub(super) fn try_open_file_external(
        &mut self,
        machine: Option<&str>,
        resolved_path: &str,
        line: Option<u32>,
        end_line: Option<u32>,
        column: Option<u32>,
        report_missing: bool,
    ) -> bool {
        let template = &self.shell.file_link_opener;
        if template.is_empty() || template[0].trim().is_empty() {
            if report_missing {
                self.show_notice(
                    "External opener not configured",
                    "Set [ui] file_link_opener in config.toml",
                );
            }
            return false;
        }
        let effective_machine = machine.or(self.remote_core_target.as_deref());
        let is_remote = machine.is_some() || self.image_paste_remote;
        if is_remote && !opener_supports_remote(template) {
            if report_missing {
                self.show_notice(
                    "Remote file opener",
                    "Include {machine} in ui.file_link_opener to open remote files externally",
                );
            }
            return false;
        }
        let Some(argv) = expand_opener_argv(
            template,
            resolved_path,
            line,
            end_line,
            column,
            effective_machine,
        ) else {
            return false;
        };
        match (self.open_external)(&argv) {
            Ok(()) => true,
            Err(err) => {
                self.show_notice("Open file failed", &err);
                true
            }
        }
    }

    /// Updates `Ctrl+Hover` / `Super+Hover` link hint over panes with zero work
    /// on unmodified mouse moves. Returns `true` only when visible hint changed.
    pub(super) fn update_link_hover(&mut self, mouse: MouseInput) -> bool {
        if mouse.kind != MouseEventKind::Moved {
            return false;
        }
        let link_mod = mouse.mods == Mods::CTRL || mouse.mods == Mods::SUPER;
        if !link_mod {
            return self.link_hover.take().is_some();
        }
        if self.help
            || self.file_preview.is_some()
            || self.popup.is_some()
            || self.dialog.is_some()
            || self.menu.is_some()
            || self.global_menu.is_some()
            || self.active_selection_pane().is_some()
        {
            return self.link_hover.take().is_some();
        }
        let next = self
            .hit_map
            .panes
            .iter()
            .find(|hit| hit.inner_rect.contains(Position::new(mouse.col, mouse.row)))
            .and_then(|hit| {
                let vt = self.displayed_pane(&hit.pane_id)?.vt_ref()?;
                let resolved = resolve_pane_link(
                    vt,
                    mouse.col.saturating_sub(hit.inner_rect.x),
                    mouse.row.saturating_sub(hit.inner_rect.y),
                )?;
                Some(match resolved {
                    ResolvedLink::Web(url) => LinkHover {
                        label: url,
                        hint: "ctrl+click open",
                    },
                    ResolvedLink::File(file) => {
                        let machine = crate::project::machine_of(&hit.pane_id);
                        let loc = file.location_suffix();
                        let label = match machine {
                            Some(m) => format!("{m}:{}{loc}", file.path),
                            None => format!("{}{loc}", file.path),
                        };
                        let hint = match self.shell.file_link_action {
                            FileLinkAction::Preview
                                if crate::file_links::is_audio_path(&file.path) =>
                            {
                                "ctrl+click play"
                            }
                            FileLinkAction::Editor
                                if crate::file_links::is_audio_path(&file.path) =>
                            {
                                "ctrl+click play"
                            }
                            FileLinkAction::Editor
                                if crate::file_links::is_image_path(&file.path) =>
                            {
                                "ctrl+click preview"
                            }
                            FileLinkAction::Preview => "ctrl+click preview",
                            FileLinkAction::Editor => "ctrl+click edit",
                            FileLinkAction::External => "ctrl+click open",
                        };
                        LinkHover { label, hint }
                    }
                })
            });
        if self.link_hover != next {
            self.link_hover = next;
            true
        } else {
            false
        }
    }

    /// Returns the centered Kitty graphics placement for an open image or HTML
    /// gallery preview modal when `terminal.kitty_graphics` is enabled.
    pub(super) fn preview_graphics_wanted(&self) -> Vec<crate::kitty_graphics::Wanted> {
        if !self.host_graphics_enabled() {
            return Vec::new();
        }
        let Some(modal) = self.file_preview.as_ref() else {
            return Vec::new();
        };
        let Some((img, image_id, generation)) = active_preview_kitty_image(modal) else {
            return Vec::new();
        };
        let body = if !self.file_preview_hits.image_area.is_empty() {
            self.file_preview_hits.image_area
        } else {
            self.file_preview_hits.body
        };
        if body.is_empty() || img.width == 0 || img.height == 0 {
            return Vec::new();
        }
        let (cell_w, cell_h) = self
            .host_facts
            .cell_px
            .filter(|&(w, h)| w > 0 && h > 0)
            .unwrap_or((8, 16));
        let avail_px_w = u64::from(body.width) * u64::from(cell_w);
        let avail_px_h = u64::from(body.height) * u64::from(cell_h);
        let scale = (avail_px_w as f64 / f64::from(img.width))
            .min(avail_px_h as f64 / f64::from(img.height))
            .min(1.0);
        let disp_px_w = ((f64::from(img.width) * scale).round() as u32).max(1);
        let disp_px_h = ((f64::from(img.height) * scale).round() as u32).max(1);
        let cols = ((f64::from(disp_px_w) / f64::from(cell_w)).round() as u32)
            .clamp(1, u32::from(body.width));
        let rows = ((f64::from(disp_px_h) / f64::from(cell_h)).round() as u32)
            .clamp(1, u32::from(body.height));
        let col = (u32::from(body.width).saturating_sub(cols) / 2) as i32;
        let row = (u32::from(body.height).saturating_sub(rows) / 2) as i32;
        vec![crate::kitty_graphics::Wanted {
            pane: super::file_preview::PREVIEW_GRAPHICS_PANE.to_owned(),
            area: body,
            cell: (cell_w, cell_h),
            image: hc_vt::KittyImageInfo {
                id: image_id,
                width: img.width,
                height: img.height,
                format: hc_vt::KittyFormat::Rgba,
                generation,
            },
            placement: hc_vt::KittyPlacement {
                image_id,
                placement_id: 1,
                z: 0,
                col,
                row,
                cols,
                rows,
                pixel_width: cols.saturating_mul(cell_w),
                pixel_height: rows.saturating_mul(cell_h),
                source_x: 0,
                source_y: 0,
                source_width: img.width,
                source_height: img.height,
                x_offset: 0,
                y_offset: 0,
            },
            duplicate: 0,
            overlay_content: true,
        }]
    }

    /// Borrows the RGBA pixel bytes of the open preview image for `HostGraphics`.
    pub(super) fn preview_image_pixels(
        &self,
        image_id: u32,
    ) -> Option<(hc_vt::KittyImageInfo, &[u8])> {
        let modal = self.file_preview.as_ref()?;
        let (img, active_id, generation) = active_preview_kitty_image(modal)?;
        if active_id != image_id {
            return None;
        }
        Some((
            hc_vt::KittyImageInfo {
                id: image_id,
                width: img.width,
                height: img.height,
                format: hc_vt::KittyFormat::Rgba,
                generation,
            },
            img.rgba.as_slice(),
        ))
    }
}

fn active_preview_kitty_image(
    modal: &super::file_preview::FilePreviewModal,
) -> Option<(&super::file_preview_image::LoadedImage, u32, u64)> {
    match &modal.status {
        FilePreviewStatus::Image(img) => Some((img, (modal.seq as u32).max(1), modal.seq)),
        FilePreviewStatus::Html(html)
            if html.mode == super::file_preview_html::HtmlViewMode::Gallery =>
        {
            let img = html.active_image()?;
            let id = ((modal.seq as u32)
                .wrapping_mul(128)
                .wrapping_add(html.image_idx as u32 + 1))
            .max(1);
            let generation = modal
                .seq
                .wrapping_mul(1024)
                .wrapping_add(html.image_idx as u64 + 1);
            Some((img, id, generation))
        }
        _ => None,
    }
}
