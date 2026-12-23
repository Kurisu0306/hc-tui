//! Herdr shell chrome ported to hc-tui. Every file names its herdr source;
//! the snapshot model is neutral so `watch::View` data projects onto herdr's
//! presentation without inventing hc-tui-specific output.

pub(crate) mod agent_age;
pub(crate) mod agent_filter;
pub(crate) mod agent_folds;
pub(crate) mod agent_groups;
pub(crate) mod agent_nesting;
pub(crate) mod agent_rows;
#[cfg(test)]
mod agent_tree_fixture;
mod agent_urgency;
mod agent_worker_names;
pub mod agents;
pub(crate) mod config_diagnostic;
pub(crate) mod copy_feedback;
pub mod detect;
pub(crate) mod dialogs;
pub(crate) mod elevation;
#[cfg(test)]
mod elevation_tests;
pub mod endpoint_agents;
pub mod endpoint_sidebar;
pub mod endpoint_sidebar_expanded;
pub mod endpoint_sidebar_row;
pub mod endpoints;
pub(crate) mod extra_hits;
pub(crate) mod global_menu;
pub(crate) mod help;
pub(crate) mod menu;
pub mod mobile;
pub mod mobile_items;
pub mod mobile_switcher;
pub mod modebar;
pub mod navigate;
pub(crate) mod navigator;
pub(crate) mod navigator_render;
pub(crate) mod notice_render;
pub mod palette;
pub mod panes;
pub mod panes_draw;
pub(crate) mod popup_frame;
#[cfg(test)]
mod popup_frame_tests;
pub(crate) mod popup_geometry;
pub(crate) mod release_notes;
pub mod render;
pub mod scroll;
pub(crate) mod scroll_hint;
pub(crate) mod search_marks;
pub(crate) mod selection_highlight;
pub(crate) mod settings;
pub(crate) mod settings_render;
pub mod sidebar_render;
pub(crate) mod sidebar_tree;
pub mod snapshot;
pub mod spans;
pub mod status;
pub mod tabs;
pub mod text;
pub(crate) mod text_editor;
pub(crate) mod title_text;
pub mod tokens;
pub(crate) mod update_modal;
pub(crate) mod update_status;
pub(crate) mod wide;
pub mod workspace;

use std::path::PathBuf;

use crate::config::{
    AgentPanelSortConfig, AgentsSidebarConfig, LiveKeybindConfig, PaneBordersConfig, PopupBackdrop,
    SidebarCollapsedModeConfig, SpacesSidebarConfig, StatusIndicatorStyle, TabBarPositionConfig,
    ToastDelivery, ToastHerdrPosition,
};
use palette::{Palette, ThemeRuntimeConfig};

/// The display-relevant configuration every chrome renderer consumes, built
/// from `Config` once per app run. Field-for-field mirror of the reference
/// `ClientShellConfig` subset hc-tui implements.
#[derive(Debug, Clone)]
pub struct ClientShellConfig {
    pub sidebar_width: u16,
    pub sidebar_min_width: u16,
    pub sidebar_max_width: u16,
    pub sidebar_start_collapsed: bool,
    pub sidebar_collapsed_mode: SidebarCollapsedModeConfig,
    pub mobile_width_threshold: u16,
    pub tab_bar_position: TabBarPositionConfig,
    pub hide_tab_bar_when_single_tab: bool,
    pub spaces: SpacesSidebarConfig,
    pub agents: AgentsSidebarConfig,
    pub agent_panel_sort: AgentPanelSortConfig,
    pub agent_panel_space_headers: bool,
    /// `ui.sidebar.layout = "tree"` — the expanded sidebar lists each space once with its
    /// agents beneath it.
    pub sidebar_tree: bool,
    /// `ui.nest_worker_terminals` — no tab for a worker; a nested row opens it
    /// in a popup.
    pub nest_worker_terminals: bool,
    pub status_indicators: StatusIndicatorStyle,
    pub popup_backdrop: PopupBackdrop,
    pub popup_shadow: bool,
    pub theme_name: String,
    pub theme_runtime: ThemeRuntimeConfig,
    pub palette: Palette,
    pub keybinds: LiveKeybindConfig,
    pub mouse_capture: bool,
    /// `ui.copy_on_select` — release copies a dragged selection and
    /// clears it; `false` retains the highlight for Ctrl+C.
    pub copy_on_select: bool,
    pub draw_host_cursor: bool,
    pub window_title: Option<crate::config::WindowTitleTemplate>,
    pub tab_bar_right: Vec<crate::config::TabBarRightEntryConfig>,
    pub tab_bar_right_separator: String,
    pub mouse_scroll_lines: usize,
    /// `[advanced] attach_history_lines` — scrollback a cold attach asks
    /// the core to replay on its first paint (0 = the screen only).
    pub attach_history_lines: u64,
    /// `[advanced] scrollback_limit_bytes` — Herdr's per-pane VT budget,
    /// used for the focused viewer and every cached observer alike.
    pub scrollback_limit_bytes: usize,
    pub right_click_passthrough_modifiers: Option<hc_vt::Mods>,
    pub prompt_new_tab_name: bool,
    pub prompt_new_workspace_name: bool,
    pub confirm_close: bool,
    /// The `[ui.toast]` projection the notification policy consumes.
    pub toast_delivery: ToastDelivery,
    pub toast_delay_seconds: u64,
    pub toast_position: ToastHerdrPosition,
    /// `[ui.toast.clipboard]` — the copied-to-clipboard card.
    pub clipboard_toast_enabled: bool,
    pub clipboard_toast_position: crate::config::ToastClipboardPosition,
    /// `[ui.sound]` — whether synthesized notification sounds ring the bell.
    pub sound: crate::config::SoundConfig,
    pub pane_borders: PaneBordersConfig,
    pub pane_gaps: bool,
    pub pane_outer_borders: bool,
    pub pane_scrollbars: bool,
    pub show_agent_labels_on_pane_borders: bool,
    pub startup_config_diagnostic: Option<String>,
    pub local_config_path: PathBuf,
    /// `keys.remote_image_paste` resolved once — `None` disables the
    /// image-paste key trigger (empty or invalid value, diagnosed at
    /// load).
    pub remote_image_paste_key: Option<crate::config::KeyCombo>,
    /// Per-endpoint chrome choices loaded at start; `persist` rewrites
    /// them from the app's live state, so this stays the at-start copy.
    pub preferences: crate::preferences::ClientChromePreferences,
    /// The endpoint's preferences file. `None` — no resolved state
    /// root — turns persistence off entirely.
    pub preferences_path: Option<PathBuf>,
}

impl ClientShellConfig {
    pub(crate) fn layout_config(&self) -> snapshot::ClientShellLayoutConfig {
        snapshot::ClientShellLayoutConfig {
            sidebar_min_width: self.sidebar_min_width,
            sidebar_max_width: self.sidebar_max_width,
            sidebar_collapsed_mode: self.sidebar_collapsed_mode,
            mobile_width_threshold: self.mobile_width_threshold,
            tab_bar_position: self.tab_bar_position,
            hide_tab_bar_when_single_tab: self.hide_tab_bar_when_single_tab,
        }
    }

    /// Build the immutable shell config from the loaded user `Config` —
    /// the same projection the reference `ClientShellConfig` performs.
    /// `diagnostic` is the startup config-diagnostic banner, if any.
    pub fn from_config(
        config: &crate::config::Config,
        appearance: Option<palette::HostAppearance>,
        diagnostic: Option<String>,
        local_config_path: std::path::PathBuf,
    ) -> Self {
        let ui = &config.ui;
        let theme_runtime = palette::ThemeRuntimeConfig::from_config(config);
        let (resolved, theme_name) = palette::resolve_effective_theme(&theme_runtime, appearance);
        Self {
            sidebar_width: ui.sidebar_width,
            sidebar_min_width: ui.sidebar_min_width,
            sidebar_max_width: ui.sidebar_max_width,
            sidebar_start_collapsed: ui.sidebar_start_collapsed,
            sidebar_collapsed_mode: ui.sidebar_collapsed_mode,
            mobile_width_threshold: ui.mobile_width_threshold,
            tab_bar_position: ui.tab_bar_position,
            hide_tab_bar_when_single_tab: ui.hide_tab_bar_when_single_tab,
            spaces: ui.sidebar.spaces.clone(),
            agents: ui.sidebar.agents.clone(),
            agent_panel_sort: ui.agent_panel_sort,
            agent_panel_space_headers: ui.agent_panel_space_headers,
            sidebar_tree: ui.sidebar.layout == crate::config::SidebarLayoutConfig::Tree,
            nest_worker_terminals: ui.nest_worker_terminals,
            status_indicators: ui.status_indicators,
            popup_backdrop: ui.popup_backdrop,
            popup_shadow: ui.popup_shadow,
            theme_name,
            theme_runtime,
            palette: resolved,
            keybinds: config.live_keybinds(),
            mouse_capture: ui.mouse_capture,
            copy_on_select: ui.copy_on_select,
            window_title: crate::config::WindowTitleTemplate::parse(&ui.window_title)
                .ok()
                .flatten(),
            draw_host_cursor: match ui.host_cursor {
                crate::config::HostCursorModeConfig::Drawn => true,
                crate::config::HostCursorModeConfig::Native => false,
                crate::config::HostCursorModeConfig::Auto => host_cursor_auto_drawn(),
            },
            tab_bar_right: ui.tab_bar_right.clone(),
            tab_bar_right_separator: ui.tab_bar_right_separator.clone(),
            mouse_scroll_lines: ui.mouse_scroll_lines(),
            attach_history_lines: config.advanced.attach_history(),
            scrollback_limit_bytes: config.advanced.scrollback_limit_bytes,
            right_click_passthrough_modifiers: ui.right_click_passthrough_modifiers().map(|mods| {
                let mut value = hc_vt::Mods::NONE;
                for (key, bit) in [
                    (crossterm::event::KeyModifiers::SHIFT, hc_vt::Mods::SHIFT),
                    (crossterm::event::KeyModifiers::CONTROL, hc_vt::Mods::CTRL),
                    (crossterm::event::KeyModifiers::ALT, hc_vt::Mods::ALT),
                    (crossterm::event::KeyModifiers::SUPER, hc_vt::Mods::SUPER),
                ] {
                    if mods.contains(key) {
                        value = value.union(bit);
                    }
                }
                value
            }),
            prompt_new_tab_name: ui.prompt_new_tab_name,
            prompt_new_workspace_name: ui.prompt_new_workspace_name,
            confirm_close: ui.confirm_close,
            toast_delivery: ui.toast.delivery,
            toast_delay_seconds: ui.toast.delay_seconds,
            toast_position: ui.toast.herdr.position,
            clipboard_toast_enabled: ui.toast.clipboard.enabled,
            clipboard_toast_position: ui.toast.clipboard.position,
            sound: ui.sound.clone(),
            pane_borders: ui.pane_borders,
            pane_gaps: ui.pane_gaps,
            pane_outer_borders: ui.pane_outer_borders,
            pane_scrollbars: ui.pane_scrollbars,
            show_agent_labels_on_pane_borders: ui.show_agent_labels_on_pane_borders,
            startup_config_diagnostic: diagnostic,
            local_config_path,
            remote_image_paste_key: config.remote_image_paste_key().ok().flatten(),
            preferences: crate::preferences::ClientChromePreferences::default(),
            preferences_path: None,
        }
    }

    /// The local endpoint's preferences: one file keyed by the core
    /// socket so two sessions never share it.
    pub fn with_local_endpoint(
        self,
        env: &hc_proto::endpoint::Env,
        socket_path: &std::path::Path,
    ) -> Self {
        match crate::preferences::path_for_local_endpoint(env, socket_path) {
            Some(path) => self.with_preferences_path(path),
            None => self,
        }
    }

    /// A remote endpoint's preferences, keyed by target + session.
    pub fn with_remote_endpoint(
        self,
        env: &hc_proto::endpoint::Env,
        target: &str,
        session: &str,
    ) -> Self {
        match crate::preferences::path_for_remote_endpoint(env, target, session) {
            Some(path) => self.with_preferences_path(path),
            None => self,
        }
    }

    /// Load the file's saved choices; a missing or malformed file
    /// leaves the defaults in place.
    pub fn with_preferences_path(mut self, path: std::path::PathBuf) -> Self {
        self.preferences = crate::preferences::load(&path).unwrap_or_default();
        self.preferences_path = Some(path);
        self
    }
}

// Derived from herdr src/platform/linux.rs (Apache-2.0).
fn host_cursor_auto_drawn() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    ["/proc/sys/kernel/osrelease", "/proc/version"]
        .iter()
        .any(|path| {
            std::fs::read_to_string(path).is_ok_and(|text| {
                let text = text.to_ascii_lowercase();
                text.contains("microsoft") || text.contains("wsl")
            })
        })
        || ["WSL_DISTRO_NAME", "WSL_INTEROP"]
            .iter()
            .any(|key| std::env::var_os(key).is_some())
        || std::path::Path::new("/run/WSL").exists()
}
