// Derived from herdr src/client/shell/config.rs and actions.rs (Apache-2.0).
use super::*;

impl App {
    pub(super) fn reload_config(&mut self) {
        let loaded = match crate::config::load_live(&self.shell.local_config_path) {
            Ok(loaded) => loaded,
            Err(diagnostics) => {
                self.shell.startup_config_diagnostic =
                    crate::config::config_diagnostic_summary(&diagnostics);
                self.sched.mark_dirty(Instant::now());
                return;
            }
        };
        let previous = self.shell.clone();
        let mut diagnostics = loaded.diagnostics;
        let invalid = |name: &str| {
            loaded
                .invalid_sections
                .iter()
                .any(|section| section == name)
        };
        let mut next = ClientShellConfig::from_config(
            &loaded.config,
            self.host_appearance,
            None,
            previous.local_config_path.clone(),
        );
        if invalid("ui") {
            next = previous.clone();
        } else if let Some(diagnostic) = loaded.config.invalid_sidebar_bounds_diagnostic() {
            diagnostics.push(format!("{diagnostic}; keeping previous [ui] settings"));
            next = previous.clone();
        }
        // Inline images come from `[terminal]` (or the older `[experimental]`
        // key). An invalid section keeps the running value, and neither an
        // invalid `[ui]` section nor its fallback above can discard it.
        (next.kitty_graphics, next.kitty_graphics_explicit) =
            match loaded.config.terminal.kitty_graphics {
                Some(enabled) if !invalid("terminal") => (enabled, enabled),
                _ if invalid("terminal") || invalid("experimental") => {
                    (previous.kitty_graphics, previous.kitty_graphics_explicit)
                }
                _ => (
                    loaded.config.kitty_graphics_enabled(),
                    loaded.config.kitty_graphics_explicit(),
                ),
            };
        next.register_herdr_app_terminals = if invalid("experimental") {
            previous.register_herdr_app_terminals
        } else {
            loaded.config.experimental.register_herdr_app_terminals
        };
        // Reload does not reset startup preferences or a user's current collapse state.
        next.sidebar_start_collapsed = previous.sidebar_start_collapsed;
        next.select_reporting_panes = previous.select_reporting_panes;
        // The endpoint's preferences file and its loaded choices carry
        // over: `from_config` starts them empty.
        next.preferences = previous.preferences.clone();
        next.preferences_path = previous.preferences_path.clone();
        next.keybinds = previous.keybinds.clone();
        if invalid("keys") {
            next.remote_image_paste_key = previous.remote_image_paste_key;
        } else {
            match loaded.config.live_keybinds_with_diagnostics() {
                Ok((keybinds, notices)) => {
                    next.keybinds = keybinds;
                    diagnostics.extend(notices);
                }
                Err(notices) => diagnostics.extend(
                    notices
                        .into_iter()
                        .map(|notice| format!("{notice}; kept current keybinds")),
                ),
            }
        }
        if invalid("theme") {
            next.theme_runtime = previous.theme_runtime;
            next.theme_name = previous.theme_name;
            next.palette = previous.palette;
        } else {
            next.theme_runtime =
                crate::chrome::palette::ThemeRuntimeConfig::from_config(&loaded.config);
            (next.palette, next.theme_name) = crate::chrome::palette::resolve_effective_theme(
                &next.theme_runtime,
                self.host_appearance,
            );
        }
        next.startup_config_diagnostic = crate::config::config_diagnostic_summary(&diagnostics);
        self.live = next.keybinds.clone();
        let old_sidebar_width = self.sidebar_width;
        if !self.sidebar_width_manual {
            self.sidebar_width = next.sidebar_width;
        }
        if self.agent_panel_sort_manual {
            next.agent_panel_sort = previous.agent_panel_sort;
        }
        let chrome_geometry_changed = old_sidebar_width != self.sidebar_width
            || previous.sidebar_min_width != next.sidebar_min_width
            || previous.sidebar_max_width != next.sidebar_max_width
            || previous.sidebar_collapsed_mode != next.sidebar_collapsed_mode
            || previous.mobile_width_threshold != next.mobile_width_threshold
            || previous.tab_bar_position != next.tab_bar_position
            || previous.hide_tab_bar_when_single_tab != next.hide_tab_bar_when_single_tab
            || previous.pane_borders != next.pane_borders
            || previous.pane_gaps != next.pane_gaps
            || previous.pane_outer_borders != next.pane_outer_borders
            || previous.pane_scrollbars != next.pane_scrollbars;
        self.shell = next;
        if chrome_geometry_changed {
            self.sizing.authorize_local_geometry();
        }
        if previous.kitty_graphics != self.shell.kitty_graphics
            || (!previous.kitty_graphics_explicit && self.shell.kitty_graphics_explicit)
        {
            self.apply_kitty_graphics();
            self.notice_unsupported_kitty_graphics();
        }
        self.prefix.reset();
        self.release_pane_mouse();
        self.chrome_drag = None;
        self.tab_press = None;
        self.workspace_press = None;
        self.tab_dragged = false;
        self.tab_drag_index = None;
        self.shell_state.reveal_focused_tab = true;
        self.shell_state.reveal_focused_workspace = true;
        self.last_window_title = None;
        self.focus_visible_worker_parent();
        self.refresh_projection();
        self.popup_resize();
        self.sync_pixel_mouse();
        self.sched.mark_dirty(Instant::now());
    }

    /// Hands the effective image gate — `terminal.kitty_graphics` AND a
    /// positive host probe — to every pane that is drawn in the layout, so
    /// attaches to come and panes already open answer image queries exactly
    /// as the app draws: a program only ever sees image support the host can
    /// really render. `set_kitty_graphics` is idempotent, so this doubles as
    /// the probe-resolution re-evaluation for existing panes.
    pub(super) fn apply_kitty_graphics(&mut self) {
        let enabled = self.host_graphics_enabled();
        self.pane.set_kitty_graphics(enabled);
        for observer in self.observers.values_mut() {
            observer.set_kitty_graphics(enabled);
        }
    }
}
