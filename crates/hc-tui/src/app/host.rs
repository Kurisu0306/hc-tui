// Derived from herdr src/client/shell/input.rs and src/terminal_theme.rs (Apache-2.0).
//! Host appearance precedence, capability replies and measured display facts.

use super::App;
use crate::chrome::palette::{HostAppearance, resolve_effective_theme};
use crate::host::{HostFacts, HostReply};

fn inferred_appearance(color: hc_vt::Rgb) -> HostAppearance {
    let luminance = u32::from(color.r) * 299 + u32::from(color.g) * 587 + u32::from(color.b) * 114;
    if luminance >= 128_000 {
        HostAppearance::Light
    } else {
        HostAppearance::Dark
    }
}

impl App {
    fn apply_appearance(&mut self, appearance: HostAppearance) {
        self.host_appearance = Some(appearance);
        if self.shell.theme_runtime.auto_switch {
            let (palette, name) =
                resolve_effective_theme(&self.shell.theme_runtime, self.host_appearance);
            self.shell.palette = palette;
            self.shell.theme_name = name;
        }
    }

    /// `true` when any measured fact moved — default colors, palette
    /// entries or cell pitch all feed painted cells. An unchanged
    /// bundle skips the pane/observer/lease re-seed entirely.
    pub fn set_host_facts(&mut self, facts: HostFacts) -> bool {
        if self.host_facts == facts {
            return false;
        }
        self.probe
            .host_facts
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if !self.host_appearance_explicit
            && self.host_facts.theme.background != facts.theme.background
            && let Some(color) = facts.theme.background
        {
            self.apply_appearance(inferred_appearance(color));
        }
        self.host_facts = facts.clone();
        self.pane.set_host_facts(facts.clone());
        for pane in self
            .observers
            .values_mut()
            .chain(self.size_leases.values_mut())
        {
            pane.set_host_facts(facts.clone());
        }
        true
    }

    /// Host image emission requires both the setting and a positive
    /// startup probe reply: an unanswered or negative probe emits none.
    pub(super) fn host_graphics_enabled(&self) -> bool {
        self.shell.kitty_graphics && self.host_kitty_graphics == Some(true)
    }

    /// The one-time notice when images were explicitly enabled in config but
    /// the host cannot draw them. Under the automatic default, unsupported
    /// hosts silently fall back to text without showing a warning.
    pub(super) fn notice_unsupported_kitty_graphics(&mut self) {
        if self.host_kitty_graphics != Some(false)
            || !self.shell.kitty_graphics
            || !self.shell.kitty_graphics_explicit
            || self.kitty_graphics_unsupported_notified
        {
            return;
        }
        self.kitty_graphics_unsupported_notified = true;
        self.show_notice(
            "Images unavailable",
            "This terminal does not support kitty graphics",
        );
    }

    /// `true` when the batch changed appearance or measured facts —
    /// what the frame paints. Capability answers (keyboard flags,
    /// pixel-mouse, device attributes) feed wire modes, not pixels.
    /// The whole batch folds into one facts application, so the ~258
    /// replies of the startup probe storm re-seed pane VTs once;
    /// appearance ordering and the probe guards are per reply, exactly
    /// as if each had arrived alone.
    pub(super) fn on_host_replies<I: IntoIterator<Item = HostReply>>(
        &mut self,
        replies: I,
    ) -> bool {
        let appearance = self.host_appearance;
        let mut facts = self.host_facts.clone();
        let mut query_colors = false;
        let graphics_before = self.host_kitty_graphics;
        for reply in replies {
            match reply {
                HostReply::KeyboardFlags(flags) if !self.probe_device_attributes => {
                    self.probe_keyboard_flags = Some(flags);
                }
                HostReply::KittyGraphics(supported) if !self.probe_device_attributes => {
                    self.host_kitty_graphics.get_or_insert(supported);
                }
                HostReply::PrimaryDeviceAttributes => {
                    self.probe_device_attributes = true;
                    // The graphics answer precedes the DA canary, so a
                    // DA without one means the host does not support it.
                    self.host_kitty_graphics.get_or_insert(false);
                }
                HostReply::SgrPixelMouse(supported) => self.host_sgr_pixel_mouse = Some(supported),
                HostReply::Dark | HostReply::Light => {
                    self.host_appearance_explicit = true;
                    self.apply_appearance(if reply == HostReply::Light {
                        HostAppearance::Light
                    } else {
                        HostAppearance::Dark
                    });
                    // A color-scheme report also refreshes the defaults/
                    // palette — batched into one re-query per batch.
                    query_colors = true;
                }
                HostReply::Background(color) if !self.host_appearance_explicit => {
                    self.apply_appearance(inferred_appearance(color));
                }
                _ => {}
            }
            crate::host::apply_reply(reply, &mut facts);
        }
        if query_colors {
            let _ = (self.host_control)(crate::host::color_query_sequence().as_bytes());
        }
        self.host_reports_key_releases = self.probe_device_attributes
            && self
                .probe_keyboard_flags
                .is_some_and(|flags| flags & 1 != 0);
        // Once per resolution, exactly when the setting is on; the
        // method itself never repeats.
        self.notice_unsupported_kitty_graphics();
        let probe_resolved = graphics_before.is_none() && self.host_kitty_graphics.is_some();
        if probe_resolved {
            // The pane-side gate is the same conjunction as emission: a
            // positive reply starts advertising (enabling a live VT is
            // safe — stored state is untouched), a negative one keeps or
            // removes it.
            self.apply_kitty_graphics();
        }
        let facts_changed = self.set_host_facts(facts);
        // Only a positive resolution turns the frame visual: images may
        // now start emitting; `false` keeps the unchanged nothing.
        let graphics_support_changed = probe_resolved && self.host_kitty_graphics == Some(true);
        appearance != self.host_appearance || facts_changed || graphics_support_changed
    }

    /// `true` when the reply changed appearance or measured facts —
    /// the single-reply case of `on_host_replies`.
    pub(super) fn on_host_reply(&mut self, reply: HostReply) -> bool {
        self.on_host_replies(std::iter::once(reply))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hc_proto::watch::{OpenRpc, OpenSub, WatchParams, Watcher};
    use std::sync::{Arc, Mutex};

    fn app(config: &crate::config::Config) -> App {
        let rpc: OpenRpc = Arc::new(|| Box::pin(std::future::pending()));
        let sub: OpenSub = Arc::new(|_| Box::pin(std::future::pending()));
        let shell = crate::chrome::ClientShellConfig::from_config(
            config,
            None,
            None,
            std::path::PathBuf::new(),
        );
        App::new(
            Watcher::with_openers(
                rpc,
                sub,
                WatchParams {
                    traversal: Some(crate::project::agent_traversal),
                    ..WatchParams::default()
                },
            ),
            Arc::new(|_| Box::pin(std::future::pending())),
            config.live_keybinds(),
            shell,
            Arc::new(super::super::Probe::default()),
        )
    }

    /// The startup probe storm (OSC 10/11 plus OSC 4;0..=255) folds
    /// into one facts application: pane VTs re-seed once, and a
    /// capability-only batch never touches the surface facts.
    #[tokio::test]
    async fn host_reply_batch_applies_facts_once_and_skips_capability_noop() {
        use std::sync::atomic::Ordering;
        let mut app = app(&crate::config::Config::default());
        let rgb = |v: u8| hc_vt::Rgb { r: v, g: v, b: v };
        let storm = std::iter::once(HostReply::Foreground(rgb(1)))
            .chain(std::iter::once(HostReply::Background(rgb(2))))
            .chain((0u16..=255).map(|i| HostReply::Palette(i as u8, rgb(i as u8))));
        assert!(app.on_host_replies(storm));
        assert_eq!(app.probe.host_facts.load(Ordering::Relaxed), 1);
        assert!(
            app.host_facts.theme.palette.iter().all(Option::is_some),
            "the storm left palette slots unset"
        );
        // Capability answers feed wire modes, not painted facts: the
        // unchanged bundle must not re-seed a single pane.
        assert!(!app.on_host_replies([
            HostReply::KeyboardFlags(1),
            HostReply::PrimaryDeviceAttributes,
            HostReply::SgrPixelMouse(true),
        ]));
        assert_eq!(app.probe.host_facts.load(Ordering::Relaxed), 1);
        assert!(app.host_reports_key_releases);
    }

    #[tokio::test]
    async fn explicit_appearance_wins_over_later_background_inference() {
        let mut config = crate::config::Config::default();
        config.theme.auto_switch = true;
        let mut app = app(&config);
        app.on_host_reply(HostReply::Background(hc_vt::Rgb {
            r: 255,
            g: 255,
            b: 255,
        }));
        assert_eq!(app.shell.theme_name, "catppuccin-latte");
        // Pinned herdr src/app/state.rs: Palette::catppuccin_latte.
        assert_eq!(
            app.shell.palette.overlay0,
            ratatui::style::Color::Rgb(156, 160, 176)
        );
        app.on_host_reply(HostReply::Dark);
        app.on_host_reply(HostReply::Background(hc_vt::Rgb {
            r: 255,
            g: 255,
            b: 255,
        }));
        assert_eq!(app.shell.theme_name, "catppuccin");
        app.on_host_reply(HostReply::Light);
        app.on_host_reply(HostReply::Background(hc_vt::Rgb { r: 0, g: 0, b: 0 }));
        assert_eq!(app.shell.theme_name, "catppuccin-latte");
    }

    #[tokio::test]
    async fn hidden_cursor_uses_explicit_anchor_then_clamped_visible_memory() {
        let mut app = app(&crate::config::Config::default());
        app.area = (120, 40);
        app.want_cursor.pos = Some((110, 35));
        app.want_cursor.anchor = Some((110, 35));
        let cursor = app.resolve_host_cursor();
        assert_eq!((cursor.x, cursor.y, cursor.visible), (110, 35, true));
        app.want_cursor.pos = None;
        app.want_cursor.anchor = Some((40, 10));
        let cursor = app.resolve_host_cursor();
        assert_eq!((cursor.x, cursor.y, cursor.visible), (40, 10, false));
        app.want_cursor.anchor = None;
        app.area = (80, 24);
        let cursor = app.resolve_host_cursor();
        assert_eq!((cursor.x, cursor.y, cursor.visible), (79, 23, false));
    }

    #[tokio::test]
    async fn scheme_and_focus_refresh_only_their_reference_queries() {
        let mut app = app(&crate::config::Config::default());
        let writes = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let sink = writes.clone();
        app.set_host_control(Box::new(move |bytes| {
            sink.lock().unwrap().push(bytes.to_vec());
            Ok(())
        }));
        app.on_host_reply(HostReply::Light);
        assert_eq!(app.shell.theme_name, "catppuccin"); // manual theme remains selected
        app.on_input(crate::app::UiEvent::Focus(true), 80);
        app.on_input(crate::app::UiEvent::Focus(false), 80);
        let writes = writes.lock().unwrap();
        // The focus-in also re-asserts input modes, a write of its own.
        assert_eq!(writes.len(), 3);
        assert!(writes[0].starts_with(b"\x1b]10;?"));
        assert!(!writes[0].windows(7).any(|w| w == b"\x1b[?996n"));
        assert_eq!(writes[1], b"\x1b[?996n");
        assert!(writes[2].starts_with(b"\x1b[?2004h"));
    }

    /// A host that rebuilt its terminal (code-server after a reconnect)
    /// forgot bracketed paste: a resize or focus-in sends the input modes
    /// again at their current values, without growing the keyboard stack.
    /// Focus reporting comes back on resize only, so a focus-in can't loop.
    #[tokio::test]
    async fn resize_and_focus_in_reassert_host_input_modes() {
        let mut app = app(&crate::config::Config::default());
        let writes = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let sink = writes.clone();
        app.set_host_control(Box::new(move |bytes| {
            sink.lock().unwrap().push(bytes.to_vec());
            Ok(())
        }));
        let has = |bytes: &[u8], needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        app.on_input(crate::app::UiEvent::Resize { cols: 90, rows: 30 }, 90);
        let resize = writes.lock().unwrap().concat();
        assert!(has(&resize, b"\x1b[?2004h"), "bracketed paste");
        assert!(has(&resize, b"\x1b[?1004h"), "focus reporting");
        assert!(
            has(&resize, b"\x1b[<u\x1b[>7u"),
            "keyboard flags replace our entry"
        );
        assert_eq!(
            has(&resize, b"\x1b[?1003h"),
            app.host_mouse_capture_active,
            "mouse capture as it is"
        );
        writes.lock().unwrap().clear();
        app.on_input(crate::app::UiEvent::Focus(true), 90);
        let focus = writes.lock().unwrap().concat();
        assert!(has(&focus, b"\x1b[?2004h"), "bracketed paste");
        assert!(
            !has(&focus, b"\x1b[?1004h"),
            "a focus-in never re-enables focus reports"
        );
    }

    #[tokio::test]
    async fn a_positive_probe_starts_advertising_images_to_existing_panes() {
        let mut config = crate::config::Config::default();
        config.terminal.kitty_graphics = Some(true);
        let mut app = app(&config);
        // The setting is on but the probe is unanswered: programs must
        // still see a terminal without image support.
        assert!(!app.pane.kitty_graphics_enabled());
        assert!(app.on_host_reply(HostReply::KittyGraphics(true)));
        assert!(app.pane.kitty_graphics_enabled());
    }

    #[tokio::test]
    async fn an_unsupported_probe_keeps_panes_without_image_support() {
        let mut config = crate::config::Config::default();
        config.terminal.kitty_graphics = Some(true);
        let mut unsupported = app(&config);
        unsupported.on_host_reply(HostReply::PrimaryDeviceAttributes);
        assert_eq!(unsupported.host_kitty_graphics, Some(false));
        assert!(!unsupported.pane.kitty_graphics_enabled());

        // Default config auto-enables images when the host probe succeeds.
        let mut auto = app(&crate::config::Config::default());
        assert!(!auto.pane.kitty_graphics_enabled());
        auto.on_host_reply(HostReply::KittyGraphics(true));
        assert!(auto.pane.kitty_graphics_enabled());

        // Explicit `kitty_graphics = false` disables images even on a capable host.
        let mut disabled = crate::config::Config::default();
        disabled.terminal.kitty_graphics = Some(false);
        let mut off = app(&disabled);
        off.on_host_reply(HostReply::KittyGraphics(true));
        assert!(!off.pane.kitty_graphics_enabled());
    }

    #[tokio::test]
    async fn graphics_support_gates_emission_and_notices_an_unsupported_host_once() {
        let mut config = crate::config::Config::default();
        config.terminal.kitty_graphics = Some(true);
        let mut positive = app(&config);
        // Before the probe resolves, no images are emitted and nothing
        // is shown to the user.
        assert!(!positive.host_graphics_enabled());
        positive.on_host_reply(HostReply::KittyGraphics(true));
        assert!(positive.host_graphics_enabled());
        assert!(positive.notice.is_none());

        // A host that answers the DA without a graphics reply is
        // unsupported: emission stays off and an explicit setting notifies once.
        let mut unsupported = app(&config);
        unsupported.on_host_reply(HostReply::PrimaryDeviceAttributes);
        assert_eq!(unsupported.host_kitty_graphics, Some(false));
        assert!(!unsupported.host_graphics_enabled());
        let notice = unsupported.notice.as_ref().expect("one-time notice");
        assert_eq!(notice.title, "Images unavailable");
        unsupported.notice = None;
        // Later probe traffic never repeats the notice.
        unsupported.on_host_reply(HostReply::PrimaryDeviceAttributes);
        assert!(unsupported.notice.is_none());

        // A negative answer is unsupported too.
        let mut negative = app(&config);
        negative.on_host_reply(HostReply::KittyGraphics(false));
        assert_eq!(negative.host_kitty_graphics, Some(false));
        assert!(!negative.host_graphics_enabled());
        assert!(negative.notice.is_some());

        // Under the automatic default (not explicitly configured), an
        // unsupported host degrades silently without raising a notice.
        let mut auto_unsupported = app(&crate::config::Config::default());
        auto_unsupported.on_host_reply(HostReply::PrimaryDeviceAttributes);
        assert_eq!(auto_unsupported.host_kitty_graphics, Some(false));
        assert!(!auto_unsupported.host_graphics_enabled());
        assert!(auto_unsupported.notice.is_none());

        // Explicit `kitty_graphics = false` never raises the notice either.
        let mut disabled = crate::config::Config::default();
        disabled.terminal.kitty_graphics = Some(false);
        let mut off = app(&disabled);
        off.on_host_reply(HostReply::PrimaryDeviceAttributes);
        assert_eq!(off.host_kitty_graphics, Some(false));
        assert!(off.notice.is_none());
    }

    #[test]
    fn background_inference_matches_the_reference_luminance_boundary() {
        assert_eq!(
            inferred_appearance(hc_vt::Rgb {
                r: 127,
                g: 127,
                b: 127
            }),
            HostAppearance::Dark
        );
        assert_eq!(
            inferred_appearance(hc_vt::Rgb {
                r: 128,
                g: 128,
                b: 128
            }),
            HostAppearance::Light
        );
    }
}
