//! Hit areas kept apart from `ShellHitMap`'s flat list so that struct, and
//! `render.rs`, stay small: the agent space headers, which the shell's render
//! pass fills, and the worker popup's buttons, which the app draws over it.
use ratatui::layout::Rect;

use super::sidebar_tab_rows::WorkspaceChild;
use super::snapshot::ClientEndpointId;

/// The `↗ keep` and `×` buttons in a worker popup's title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PopupButtons {
    pub keep: Rect,
    pub close: Rect,
}

/// The extra hit areas, rebuilt every frame: the space headers come from the
/// shell render, `popup_buttons` from the app.
#[derive(Debug, Default, Clone)]
pub(crate) struct ExtraHits {
    /// Set only while a worker popup is drawn.
    pub popup_buttons: Option<PopupButtons>,
    /// The fold control at the right edge of each space header in the
    /// single-machine agents list or tree sidebar, with the space name it
    /// folds. The rest of the header only names its space.
    pub agent_space_headers: Vec<(Rect, String)>,
    /// The same in the multi-machine panel, with the machine.
    pub endpoint_agent_space_headers: Vec<(Rect, ClientEndpointId, String)>,
    /// Space chips under the agents title; `None` is the leading `all` chip.
    pub agent_filter_chips: Vec<(Rect, Option<super::agent_filter::AgentPanelFilter>)>,
    /// Whether any drawn agent row shows how long ago its state changed.
    pub agent_ages_shown: bool,
    /// Explicit collapse/expand toggles on parent agent rows, matched before row activation.
    pub agent_helper_toggles: Vec<(Rect, ClientEndpointId, String)>,
    /// Clickable `▸ +N helper(s)` summary rows for folded parent agents.
    pub agent_helper_summaries: Vec<(Rect, ClientEndpointId, String)>,
    /// Clickable `▾ pinned N` / `▸ pinned N` header row when `pinned_agents` shows pinned agents.
    pub agent_pinned_header: Option<Rect>,
    /// Clickable `▸ idle N` / `▾ idle N` header row when `fold_idle_agents` shows an idle group.
    pub agent_idle_header: Option<Rect>,
    /// Clickable top search/jump trigger bar in compact mode when `sidebar_search_bar` is enabled.
    pub sidebar_search: Option<Rect>,
    /// `workspace_tab_rows`: each tab, agent and `+N more` row under a
    /// workspace in the expanded sidebar, with its machine.
    pub workspace_children: Vec<(Rect, ClientEndpointId, WorkspaceChild)>,
}
