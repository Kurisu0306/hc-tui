// Derived from herdr src/client/shell/input.rs and composition.rs (Apache-2.0).
use super::*;

impl App {
    /// One neutral input event. Returns `true` when client visual state may
    /// have changed (pass-through mouse moves/wheels that only forward bytes
    /// to a tracking pane return `false`).
    pub(super) fn on_input(&mut self, ev: UiEvent, width: u16) -> bool {
        // While an image read is in flight, terminal-directed input —
        // keys, pastes, IME text — queues behind it in order; mouse,
        // resize and focus keep running. Replayed events from the
        // finished read skip the hold so the drain cannot re-queue.
        if !self.image_read_replay
            && matches!(ev, UiEvent::Key(_) | UiEvent::Paste(_) | UiEvent::Text(_))
            && let Some(read) = self.image_read.as_mut()
        {
            read.held.push_back(ev);
            return true;
        }
        let before = self.focused.clone();
        let mode_before = self.mode.clone();
        let mut dirty = true;
        match ev {
            UiEvent::Resize { cols, rows } => {
                self.area = (cols, rows);
                self.sizing.authorize_local_geometry();
                // Last frame's overlay hit rectangles no longer match
                // the screen: the next draw rebuilds them, and a stale
                // "confirmation visible" never confirms a deletion.
                self.worktree_hits = Default::default();
                self.popup_resize();
                if let Some(geometry) = crate::mouse_geometry::HostGeometry::current() {
                    let pitch = (
                        geometry.width_px / u32::from(geometry.cols),
                        geometry.height_px / u32::from(geometry.rows),
                    );
                    if pitch.0 > 0 && pitch.1 > 0 {
                        self.on_host_reply(crate::host::HostReply::CellSize {
                            width_px: pitch.0,
                            height_px: pitch.1,
                        });
                    }
                }
                self.refresh_host_input_modes(true);
            }
            UiEvent::Focus(focused) => {
                self.outer_focused = Some(focused);
                if focused {
                    let _ = (self.host_control)(crate::host::SCHEME_QUERY.as_bytes());
                    self.refresh_host_input_modes(false);
                    self.mark_active_seen();
                } else {
                    self.release_pane_leases();
                }
                self.pane.focused(focused);
            }
            UiEvent::Paste(text) => {
                // Paste is never parsed as UI keys. The image bridge
                // claims an empty paste (image-only Ctrl+Shift+V) or a
                // single dropped image path on remote-capable targets;
                // anything else stays text exactly as before.
                if !self.try_image_paste_bridge(&text) {
                    // The reference's Paste arm: an open copy-mode search
                    // prompt takes the text first, and a popup selection
                    // clears on the same event.
                    self.clear_popup_selection();
                    let lossy = String::from_utf8_lossy(&text);
                    if self.insert_copy_search_text(&lossy) || self.insert_dialog_text(&lossy) {
                        // The copy search prompt or dialog consumed it.
                    } else if self.insert_worktree_text(&lossy) {
                        // The worktree overlay's focused editor consumed it.
                    } else if self.insert_file_preview_text(&lossy) {
                        // The file preview overlay consumed paste (search or swallow).
                    } else if self.help {
                        if self.help_state.search_focused && self.help_state.query.insert(&lossy) {
                            self.help_state.scroll = 0;
                        }
                    } else if let Some(navigator) = self.navigator.as_mut() {
                        // `insert_overlay_text`: the focused search takes
                        // paste as query text; unfocused, the overlay eats it.
                        if navigator.search_focused && navigator.query.insert(&lossy) {
                            navigator.filter = None;
                            navigator.selected = None;
                        }
                    } else if self.overlay_eats_text() {
                        // Non-text modal overlays eat paste while open.
                    } else if self.popup_paste(&text) {
                        // The popup terminal owns paste while open.
                    } else if self.peek.is_some() {
                        // Peek is observe-only — eat it.
                    } else if self.mode == Mode::Normal && !self.prefix.armed() {
                        self.reset_displayed_scroll();
                        self.pane.paste(&text);
                    }
                }
            }
            UiEvent::Key(key) => self.on_key(key, width),
            UiEvent::Text(text) => {
                // IME/commit text: bytes only, never a UI binding.
                if self.insert_copy_search_text(&text) || self.insert_dialog_text(&text) {
                    // The copy search prompt or dialog consumed it.
                } else if self.insert_worktree_text(&text) {
                    // The worktree overlay's focused editor consumed it.
                } else if self.insert_file_preview_text(&text) {
                    // The file preview overlay consumed IME text (search or swallow).
                } else if self.help {
                    if self.help_state.search_focused && self.help_state.query.insert(&text) {
                        self.help_state.scroll = 0;
                    }
                } else if let Some(navigator) = self.navigator.as_mut() {
                    if navigator.search_focused && navigator.query.insert(&text) {
                        navigator.filter = None;
                        navigator.selected = None;
                    }
                } else if self.overlay_eats_text() {
                    // Non-text modal overlays eat IME text while open.
                } else if self.popup_text(text.clone().into_bytes()) {
                    // The popup terminal owns IME text while open.
                } else if self.peek.is_some() {
                    // Peek is observe-only — eat it.
                } else if self.mode == Mode::Normal && !self.prefix.armed() {
                    self.reset_displayed_scroll();
                    self.pane.input_encoded(text.into_bytes());
                }
            }
            UiEvent::Mouse(mouse) => {
                dirty = self.on_host_mouse(mouse) == pane_mouse::MouseOutcome::Changed;
            }
            UiEvent::Unsupported => {
                dirty = false;
            }
            UiEvent::InputRejected(reason) => self.reject_input(reason),
        }
        self.resume_mobile_switcher_if_ready();
        if self.focused != before && self.mode != Mode::Navigate {
            self.sizing.authorize_local_focus();
            self.previous_pane = before.clone();
            self.persist_focus();
        }
        dirty || self.focused != before || self.mode != mode_before
    }

    /// Overlays with no text field that sit over the pane (when no popup
    /// terminal is on top) and must swallow paste and IME/committed text
    /// rather than leaking it to the pane behind.
    fn overlay_eats_text(&self) -> bool {
        self.settings.is_some()
            || self.update_modal.is_some()
            || (self.popup.is_none()
                && (self.popup_pending.is_some()
                    || self.machines.is_some()
                    || self.menu.is_some()
                    || self.global_menu.is_some()))
    }

    /// Derived from herdr src/client/shell/input.rs `host_text_commit`
    /// (Apache-2.0): while the host reports every key as an escape
    /// code, plain arriving text is an IME/compose commit — forward it
    /// as text, never as invented key reports. A legacy host keeps
    /// only non-ASCII text on this route; non-ASCII has no key.
    pub(super) fn host_text_commit(&self, key: &input::TerminalKey) -> Option<String> {
        if !self.host_reports_all_keys
            || key.input.action != hc_vt::Action::Press
            || self.mode != Mode::Normal
            || self.help
            || self.file_preview.is_some()
            || self.dialog.is_some()
            || self.worktree.is_some()
            || self.navigator.is_some()
            || self.overlay_eats_text()
            || (self.popup.is_none() && self.peek.is_some())
        {
            return None;
        }
        let plain_text = key.vt_bytes.first().is_some_and(|b| *b != 0x1b);
        // Our `Mode::Normal` includes the armed prefix — the reference's
        // `mode != Terminal` check covers its separate Prefix mode, so
        // the armed prefix must also opt out (#5255 direction reversed:
        // Ctrl+B then plain text still runs bindings).
        if self.prefix.armed() {
            return None;
        }
        let text = key.text_commit.as_ref().filter(|_| plain_text)?;
        (self.host_reports_key_releases || !text.is_ascii()).then(|| text.clone())
    }

    /// `shell_runtime.rs::sync_client_shell_keyboard_report_all`: the
    /// host push escalates to report-all while the pane negotiates it
    /// or a binding mode is active — pop + push, same base flags.
    pub(super) fn sync_keyboard_report_all(&mut self) {
        const REPORT_ALL: u8 = 0b0000_1000;
        let pane_wants = self
            .pane
            .vt()
            .and_then(|vt| vt.kitty_flags().ok())
            .is_some_and(|f| f & REPORT_ALL != 0);
        let desired = pane_wants || self.mode == Mode::Navigate || self.prefix.armed();
        if desired == self.host_reports_all_keys {
            return;
        }
        if (self.host_control)(&keyboard_flags(desired)).is_ok() {
            self.host_reports_all_keys = desired;
        }
    }

    /// Re-sends the input modes `TermGuard` enabled, at their current
    /// values. A host that rebuilt its terminal (code-server after a
    /// browser reload or reconnect) forgets them: a paste then arrives
    /// as bare keys and Shift+Enter as Enter. Resize and focus-in are
    /// the events such a host still delivers. Focus reporting is
    /// re-enabled on resize only: a focus-in proves it is still on, and
    /// a host that answers the enable with a focus report would loop.
    pub(super) fn refresh_host_input_modes(&mut self, focus_reporting: bool) {
        let mut sequence = b"\x1b[?2004h".to_vec();
        if focus_reporting {
            sequence.extend_from_slice(b"\x1b[?1004h");
        }
        // Pop + push replaces our keyboard entry; a host that reset its
        // stack ignores the pop, so repeats never grow it.
        sequence.extend(keyboard_flags(self.host_reports_all_keys));
        if let Some(mode) = crate::term::host_modify_other_keys_mode() {
            sequence.extend_from_slice(mode.as_bytes());
        }
        if let Ok(mouse) = crate::terminal_modes::mouse_capture_sequence(
            self.host_mouse_capture_active,
            self.host_pixel_mouse_active,
        ) {
            sequence.extend(mouse);
        }
        let _ = (self.host_control)(&sequence);
    }

    /// Injects the host-mode control sink (keyboard pop/push bytes).
    /// The default is inert so tests never touch a real terminal.
    pub fn set_host_control(&mut self, sink: HostControlSink) {
        self.host_control = sink;
        self.last_window_title = None;
    }

    /// `set_host_erase_byte`: only a measured `^H` VERASE arms the
    /// Backspace rewrite — never assumed.
    pub fn set_host_erase_byte(&mut self, erase: Option<u8>) {
        self.host_erase_is_ctrl_h = erase == Some(0x08);
    }

    /// Derived from herdr src/client/shell/input.rs `host_erase_key`
    /// (Apache-2.0): a raw 0x08 (or ESC 0x08) from a `^H`-erase host is
    /// its Backspace key — reissued with kind and raw bytes preserved.
    pub(super) fn host_erase_key(&self, key: input::TerminalKey) -> input::TerminalKey {
        if !self.host_erase_is_ctrl_h {
            return key;
        }
        let mods = match key.vt_bytes.as_slice() {
            [0x08] => hc_vt::Mods::NONE,
            [0x1b, 0x08] => hc_vt::Mods::ALT,
            _ => return key,
        };
        input::TerminalKey::new(hc_vt::KeyInput {
            key: hc_vt::Key::Backspace,
            mods,
            action: key.input.action,
        })
        .with_vt_bytes(key.vt_bytes)
    }
}

/// Pops hc-tui's host keyboard entry and pushes its flags again: base
/// 1|2|4 = 7 (`ime_compatible_keyboard_enhancement_flags`), plus
/// REPORT_ALL_KEYS (8) and ASSOCIATED_TEXT (16) = 31 when report-all is
/// on (`terminal_modes.rs`).
fn keyboard_flags(report_all: bool) -> Vec<u8> {
    let mut sequence = b"\x1b[<u".to_vec();
    sequence.extend_from_slice(if report_all {
        b"\x1b[>31u".as_slice()
    } else {
        b"\x1b[>7u".as_slice()
    });
    sequence
}
