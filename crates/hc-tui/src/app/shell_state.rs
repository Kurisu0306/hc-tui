//! The chrome state `ShellRenderState` borrows each frame — scroll
//! offsets, collapse sets, reveal flags and the sidebar split. Split
//! out of `mod.rs` to keep it under the file-size cap.

#[path = "agent_status_clock.rs"]
pub(crate) mod agent_status_clock;

use crate::chrome::snapshot::ClientEndpointId;

/// Per-frame mutable chrome state.
#[derive(Default)]
pub(crate) struct ShellState {
    pub collapsed_endpoints: std::collections::HashSet<ClientEndpointId>,
    pub collapsed_groups: std::collections::HashSet<String>,
    pub remote_collapsed_groups:
        std::collections::HashMap<ClientEndpointId, std::collections::HashSet<String>>,
    /// Folded space groups of the agents list, by space name — local
    /// endpoint and per remote machine, like the sidebar's group folds.
    pub collapsed_agent_spaces: std::collections::HashSet<String>,
    pub remote_collapsed_agent_spaces:
        std::collections::HashMap<ClientEndpointId, std::collections::HashSet<String>>,
    /// Space the agents list is narrowed to. Chosen by clicking a chip,
    /// never saved.
    pub agent_panel_filter: Option<crate::chrome::agent_filter::AgentPanelFilter>,
    /// Explicitly expanded nested-helper parent pane ids, local and per remote machine.
    pub expanded_agent_helpers: std::collections::HashSet<String>,
    pub remote_expanded_agent_helpers:
        std::collections::HashMap<ClientEndpointId, std::collections::HashSet<String>>,
    /// Manual expansion toggle for the trailing `idle` group (`None` = collapsed default).
    pub agent_idle_group_expanded: Option<bool>,
    pub pinned_agents: std::collections::HashSet<String>,
    pub remote_pinned_agents:
        std::collections::HashMap<ClientEndpointId, std::collections::HashSet<String>>,
    /// Manual expansion toggle for the `pinned` group (`None` = expanded default).
    pub agent_pinned_group_expanded: Option<bool>,
    pub workspace_scroll: usize,
    pub agent_scroll: usize,
    pub tab_scroll: usize,
    pub reveal_focused_workspace: bool,
    pub reveal_focused_tab: bool,
    /// A frame should scroll the agents list to the focused agent row —
    /// armed by a focus change, consumed by whichever agents list draws.
    pub reveal_focused_agent: bool,
    pub sidebar_collapsed: bool,
    /// Expanded sidebar's spaces:agents split, `0.0..=1.0`.
    pub sidebar_section_split: f32,
    pub reveal_navigation_workspace: bool,
    /// Mobile switcher viewport scroll (Navigate mode under
    /// `mobile_width_threshold` — the switcher is the mobile picker).
    pub mobile_switcher_scroll: usize,
    /// Scrolls the switcher to the pending workspace highlight on move.
    pub reveal_mobile_workspace: bool,
    pub machine_diagnostics: crate::chrome::render::MachineDiagnostics,
    /// Client-observed status transition clock for compact agent elapsed age.
    pub agent_status_clock: agent_status_clock::AgentStatusClock,
    /// Split/pane border cells keyed by the last frame's layout.
    pub border_cache: crate::chrome::panes_draw::PaneBorderCache,
}
