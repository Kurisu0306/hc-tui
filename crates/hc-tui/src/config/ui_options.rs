// Derived from herdr src/config/model.rs (Apache-2.0).
use super::*;

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct WorktreesConfig {
    /// Root directory under which Herdr creates <repo>/<branch-slug> checkouts.
    pub directory: String,
}

impl Default for WorktreesConfig {
    fn default() -> Self {
        Self {
            directory: "~/.herdr/worktrees".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub sidebar_width: u16,
    /// Minimum sidebar width (columns) when expanded. Default: 18.
    pub sidebar_min_width: u16,
    /// Maximum sidebar width (columns) when expanded. Default: 36.
    pub sidebar_max_width: u16,
    /// Start with the sidebar collapsed. Default: false.
    pub sidebar_start_collapsed: bool,
    /// Collapsed sidebar presentation. Default: compact.
    pub sidebar_collapsed_mode: SidebarCollapsedModeConfig,
    /// Width at or below which the mobile single-column layout applies. Default: 64.
    pub mobile_width_threshold: u16,
    /// Capture mouse input for the mouse UI. Default: true.
    pub mouse_capture: bool,
    /// Notification sound policy. Default: enabled.
    pub sound: SoundConfig,
    /// Toast notification delivery and timing. Default: off.
    pub toast: ToastConfig,
    /// Copy text selected with the mouse. Default: true.
    pub copy_on_select: bool,
    /// Host cursor policy. Default: auto.
    pub host_cursor: HostCursorModeConfig,
    /// Modifier that lets right-click gestures pass through to pane apps.
    pub right_click_passthrough_modifier: RightClickPassthroughModifierConfig,
    /// Force a full redraw when the outer terminal regains focus. Default: true.
    pub redraw_on_focus_gained: bool,
    /// Lines to scroll per mouse wheel notch. Default: 3.
    pub mouse_scroll_lines: Option<NonZeroUsize>,
    /// Ask for confirmation before closing a workspace. Default: true.
    pub confirm_close: bool,
    /// Ask for a tab name before creating a new tab. Default: true.
    pub prompt_new_tab_name: bool,
    /// Ask for a workspace name before interactive creation. Default: false.
    pub prompt_new_workspace_name: bool,
    /// Draw borders around split panes. Default: auto.
    pub pane_borders: PaneBordersConfig,
    /// Draw borders along the outside edge of the pane area. Default: true.
    pub pane_outer_borders: bool,
    /// Draw interactive scrollbars beside terminal panes. Default: true.
    pub pane_scrollbars: bool,
    /// Keep split panes visually separated instead of sharing divider borders. Default: true.
    pub pane_gaps: bool,
    /// Show agent labels in split pane borders when no manual pane label is set. Default: false.
    pub show_agent_labels_on_pane_borders: bool,
    /// Hide the tab row when the workspace has one tab. Default: false.
    pub hide_tab_bar_when_single_tab: bool,
    /// Tab row placement. Default: top.
    pub tab_bar_position: TabBarPositionConfig,
    /// Ordered entries shown at the right edge of the tab row. Empty by default.
    pub tab_bar_right: Vec<TabBarRightEntryConfig>,
    /// Text inserted between visible right-side tab bar entries. Default: one space.
    pub tab_bar_right_separator: String,
    /// Format for the outer terminal window title.
    pub window_title: String,
    /// Agent sidebar ordering. Saved values are "spaces" or "priority". Default: "priority".
    pub agent_panel_sort: AgentPanelSortConfig,
    /// Head each space's agents with the space's name when the agent panel
    /// is sorted by space, as the herdr app's grouped list does. Default: false.
    pub agent_panel_space_headers: bool,
    /// hc-tui's own key: give a terminal started from another terminal (a
    /// worker) with no placement of its own no tab and no pane. Its agent
    /// row nests under the parent's and opens the worker in a popup, and it
    /// is hidden once finished, as the herdr app does. Default: false (the
    /// flat herdr TUI behaviour).
    pub nest_worker_terminals: bool,
    /// Agent status indicator style. Saved values are "dots" or "symbols". Default: "dots".
    pub status_indicators: StatusIndicatorStyle,
    /// Backdrop treatment behind modal popups ("dim" or "none"). Default: "dim".
    pub popup_backdrop: PopupBackdrop,
    /// Draw a 1-cell drop shadow around modal popups and context menus. Default: true.
    pub popup_shadow: bool,
    /// Expanded sidebar row composition.
    pub sidebar: SidebarConfig,
    /// Accent color for highlights, borders, and navigation UI.
    pub accent: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            sidebar_width: 26,
            sidebar_min_width: 18,
            sidebar_max_width: 36,
            sidebar_start_collapsed: false,
            sidebar_collapsed_mode: SidebarCollapsedModeConfig::Compact,
            mobile_width_threshold: DEFAULT_MOBILE_WIDTH_THRESHOLD,
            mouse_capture: true,
            sound: SoundConfig::default(),
            toast: ToastConfig::default(),
            copy_on_select: true,
            host_cursor: HostCursorModeConfig::Auto,
            right_click_passthrough_modifier: RightClickPassthroughModifierConfig::default(),
            redraw_on_focus_gained: true,
            mouse_scroll_lines: None,
            confirm_close: true,
            prompt_new_tab_name: true,
            prompt_new_workspace_name: false,
            pane_borders: PaneBordersConfig::Auto,
            pane_outer_borders: true,
            pane_scrollbars: true,
            pane_gaps: true,
            show_agent_labels_on_pane_borders: false,
            hide_tab_bar_when_single_tab: false,
            tab_bar_position: TabBarPositionConfig::Top,
            tab_bar_right: Vec::new(),
            tab_bar_right_separator: " ".into(),
            window_title: super::window_title::default_window_title(),
            agent_panel_sort: AgentPanelSortConfig::Spaces,
            agent_panel_space_headers: true,
            nest_worker_terminals: true,
            status_indicators: StatusIndicatorStyle::Symbols,
            popup_backdrop: PopupBackdrop::Dim,
            popup_shadow: true,
            sidebar: SidebarConfig::default(),
            accent: "cyan".into(),
        }
    }
}

impl UiConfig {
    pub fn mouse_scroll_lines(&self) -> usize {
        self.mouse_scroll_lines
            .map(NonZeroUsize::get)
            .unwrap_or(DEFAULT_MOUSE_SCROLL_LINES)
    }

    pub fn right_click_passthrough_modifiers(&self) -> Option<KeyModifiers> {
        self.right_click_passthrough_modifier.modifiers()
    }
}

/// The `[advanced]` section: Herdr's scrollback budget plus hc-tui's own
/// attach-history key. Parsing is tolerant like every other section, so a
/// config written for Herdr alone keeps working.
#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct AdvancedConfig {
    /// Herdr's key: maximum scrollback retained per pane terminal, in
    /// bytes. Default: 10000000. Herdr passes it straight to the terminal;
    /// hc-tui gives the same budget to the focused VT and to every cached
    /// observer (see `docs/runtime.md`).
    #[serde(alias = "scrollback_lines")]
    pub scrollback_limit_bytes: usize,
    /// hc-tui's own key: scrollback lines a *cold* attach asks the core to
    /// replay on its first paint. Default: 5000; `0` asks for the screen
    /// only. Clamped to `MAX_ATTACH_HISTORY_LINES`.
    pub attach_history_lines: u64,
}

impl Default for AdvancedConfig {
    fn default() -> Self {
        Self {
            scrollback_limit_bytes: DEFAULT_SCROLLBACK_LIMIT_BYTES,
            attach_history_lines: DEFAULT_ATTACH_HISTORY_LINES,
        }
    }
}

impl AdvancedConfig {
    /// The history a cold attach asks for, clamped to a size the first
    /// paint can still justify.
    pub fn attach_history(&self) -> u64 {
        self.attach_history_lines.min(MAX_ATTACH_HISTORY_LINES)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ExperimentalConfig {
    /// Deprecated compatibility key for `terminal.kitty_graphics`.
    pub kitty_graphics: Option<bool>,
    /// While prefix mode is active, switch the host input source to ASCII.
    pub switch_ascii_input_source_in_prefix: bool,
    /// Herdr-side session history flag; hc-tui accepts and ignores it.
    pub pane_history: Option<bool>,
}
