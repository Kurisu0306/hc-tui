use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::config::{AgentPanelSortConfig, SidebarCollapsedModeConfig, SpaceIdentityMarkStyle};

use super::ClientShellConfig;
use super::agent_folds::AgentFolds;
use super::render::{ShellHitMap, ShellRenderState, UpdateBadge, render_shell};
use super::sidebar_compact::CompactRenderContext;
use super::sidebar_rail_entries::{
    format_rail_blocked_badge, format_rail_helper_summary, format_rail_pinned_count,
    rail_mark_style,
};
use super::snapshot::{
    ClientEndpointId, ClientEndpointStatus, ClientShellAgent, ClientShellEndpoint,
    ClientShellLayout, ClientShellSnapshot, ClientShellTab, ClientShellWorkspace,
    ClientShellWorktree,
};
use super::status::AgentStatus;

pub(super) fn test_config(mode: SidebarCollapsedModeConfig) -> ClientShellConfig {
    let mut cfg = crate::config::Config::default();
    cfg.ui.sidebar_collapsed_mode = mode;
    cfg.ui.mobile_width_threshold = 4;
    cfg.ui.agent_panel_sort = AgentPanelSortConfig::Spaces;
    cfg.ui.agent_panel_space_headers = true;
    ClientShellConfig::from_config(&cfg, None, None, PathBuf::new())
}

pub(super) fn ep(
    endpoint_id: ClientEndpointId,
    label: &str,
    status: ClientEndpointStatus,
    snapshot: Option<&ClientShellSnapshot>,
) -> ClientShellEndpoint {
    ClientShellEndpoint {
        endpoint_id,
        label: label.into(),
        status,
        detail: None,
        snapshot: snapshot.cloned().map(Box::new),
        snapshot_generation: snapshot.map(|_| 1),
        agent_recency: HashMap::new(),
    }
}

fn ws(
    id: &str,
    label: &str,
    number: usize,
    status: AgentStatus,
    focused: bool,
    worktree: Option<ClientShellWorktree>,
) -> ClientShellWorkspace {
    ClientShellWorkspace {
        workspace_id: id.into(),
        active_tab_id: format!("tab-{id}"),
        new_workspace_cwd: "/home/user/repo".into(),
        number,
        label: label.into(),
        folder_name: None,
        custom_label: !label.is_empty(),
        branch: None,
        git_ahead_behind: None,
        tokens: Vec::new(),
        checkout: None,
        worktree,
        focused,
        agent_status: status,
    }
}

pub(super) fn agent(
    pane_id: &str,
    workspace_id: &str,
    status: AgentStatus,
    focused: bool,
    parent: Option<&str>,
) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: workspace_id.into(),
        tab_id: format!("tab-{workspace_id}"),
        name: Some(format!("agent-{pane_id}")),
        parent: parent.map(str::to_owned),
        display_agent: None,
        agent: None,
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        status_msg: None,
        agent_status: status,
        reason: None,
        status_ms: None,
        state_change_seq: 0,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused,
        worker_popup: parent.is_some(),
    }
}

pub(super) fn rich_snapshot() -> ClientShellSnapshot {
    let linked = Some(ClientShellWorktree {
        key: "group-1".into(),
        label: "acme-shop".into(),
        is_linked_worktree: true,
    });
    let workspaces = vec![
        ws("ws-acme", "acme-shop", 1, AgentStatus::Working, true, None),
        ws("ws-core", "core-api", 2, AgentStatus::Blocked, false, None),
        ws(
            "ws-docs",
            "docs-site",
            3,
            AgentStatus::Working,
            false,
            linked,
        ),
        ws("ws-ops", "ops-kit", 4, AgentStatus::Idle, false, None),
    ];
    let tabs = workspaces
        .iter()
        .map(|w| ClientShellTab {
            tab_id: w.active_tab_id.clone(),
            workspace_id: w.workspace_id.clone(),
            number: w.number,
            label: "shell".into(),
            custom_label: false,
            zoomed: false,
            focused: w.focused,
            agent_status: w.agent_status,
        })
        .collect();
    ClientShellSnapshot {
        boot_id: "boot-1".into(),
        revision: 1,
        focused_workspace_id: Some("ws-acme".into()),
        focused_tab_id: Some("tab-ws-acme".into()),
        focused_pane_id: Some("p-1".into()),
        tab_bar_right: Vec::new(),
        tab_bar_right_separator: String::new(),
        agent_order: Vec::new(),
        agent_view_label: None,
        workspaces,
        tabs,
        panes: Vec::new(),
        agents: vec![
            agent("p-1", "ws-acme", AgentStatus::Working, true, None),
            agent("p-2", "ws-acme", AgentStatus::Blocked, false, Some("p-1")),
            agent("p-3", "ws-acme", AgentStatus::Working, false, Some("p-1")),
            agent("p-4", "ws-core", AgentStatus::Blocked, false, None),
            agent("p-5", "ws-docs", AgentStatus::Idle, false, None),
            agent("p-6", "ws-ops", AgentStatus::Idle, false, None),
        ],
        commands: Vec::new(),
    }
}

pub(super) fn with_render_state<R>(
    endpoints: &[ClientShellEndpoint],
    collapsed_endpoints: &HashSet<ClientEndpointId>,
    folds: AgentFolds<'_>,
    ws_scroll: &mut usize,
    update_badge: UpdateBadge<'_>,
    f: impl FnOnce(ShellRenderState<'_>) -> R,
) -> R {
    let diag = super::render::MachineDiagnostics;
    let (collapsed_groups, remote_groups) = (HashSet::new(), HashMap::new());
    let (mut ag_scroll, mut tab_scroll) = (0, 0);
    let (mut rw, mut rt, mut ra, mut rn) = (false, false, false, false);
    f(ShellRenderState {
        machine_diagnostics: &diag,
        endpoints,
        active_endpoint_id: &ClientEndpointId::Local,
        collapsed_endpoints,
        collapsed_groups: &collapsed_groups,
        remote_collapsed_groups: &remote_groups,
        agent_folds: folds,
        workspace_scroll: ws_scroll,
        agent_scroll: &mut ag_scroll,
        tab_scroll: &mut tab_scroll,
        reveal_focused_workspace: &mut rw,
        reveal_focused_tab: &mut rt,
        reveal_focused_agent: &mut ra,
        active_worker_popup: None,
        sidebar_collapsed: true,
        sidebar_section_split: 0.5,
        tab_drag_insert_index: None,
        selected_workspace_id: None,
        reveal_navigation_workspace: &mut rn,
        dragged_workspace_id: None,
        workspace_drop_indicator_row: None,
        update_badge,
        compact: CompactRenderContext::default(),
    })
}

pub(super) fn render_single(
    width: u16,
    height: u16,
    config: &ClientShellConfig,
    snapshot: &ClientShellSnapshot,
    update_badge: UpdateBadge<'_>,
) -> (Buffer, ShellHitMap, ClientShellLayout) {
    let layout = config.layout_config().layout(width, height, true, 1, 24);
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
    let collapsed_ep = HashSet::new();
    let collapsed_agent_spaces = HashSet::from(["docs-site".to_owned()]);
    let pinned = HashSet::from(["p-4".to_owned()]);
    let mut folds = AgentFolds::empty();
    folds.local = &collapsed_agent_spaces;
    folds.pinned_local = &pinned;
    let endpoints = [ep(
        ClientEndpointId::Local,
        "local",
        ClientEndpointStatus::Online,
        Some(snapshot),
    )];
    let mut ws_scroll = 0;
    let hits = with_render_state(
        &endpoints,
        &collapsed_ep,
        folds,
        &mut ws_scroll,
        update_badge,
        |s| render_shell(&mut buffer, layout, snapshot, config, s),
    );
    (buffer, hits, layout)
}

pub(super) fn assert_buffers_match(left: &Buffer, right: &Buffer) {
    assert_eq!(left.area, right.area);
    for y in left.area.y..left.area.bottom() {
        for x in left.area.x..left.area.right() {
            let (l, r) = (&left[(x, y)], &right[(x, y)]);
            assert_eq!(
                (l.symbol(), l.fg, l.bg, l.modifier),
                (r.symbol(), r.fg, r.bg, r.modifier),
                "({x}, {y})"
            );
        }
    }
}

#[test]
fn formatting_helpers_handle_boundaries_cleanly() {
    assert_eq!(
        rail_mark_style(SpaceIdentityMarkStyle::None),
        SpaceIdentityMarkStyle::Letter
    );
    assert_eq!(
        rail_mark_style(SpaceIdentityMarkStyle::Letter),
        SpaceIdentityMarkStyle::Letter
    );
    assert_eq!(
        rail_mark_style(SpaceIdentityMarkStyle::Color),
        SpaceIdentityMarkStyle::Color
    );

    assert_eq!(format_rail_blocked_badge(0), None);
    assert_eq!(format_rail_blocked_badge(1).as_deref(), Some(" 1!"));
    assert_eq!(format_rail_blocked_badge(9).as_deref(), Some(" 9!"));
    assert_eq!(format_rail_blocked_badge(10).as_deref(), Some("10!"));
    assert_eq!(format_rail_blocked_badge(99).as_deref(), Some("99!"));
    assert_eq!(format_rail_blocked_badge(100).as_deref(), Some("99+!"));

    assert_eq!(format_rail_pinned_count(1), "1");
    assert_eq!(format_rail_pinned_count(9), "9");
    assert_eq!(format_rail_pinned_count(10), "9+");

    assert_eq!(format_rail_helper_summary(1), "▸+1");
    assert_eq!(format_rail_helper_summary(99), "▸+99");
    assert_eq!(format_rail_helper_summary(100), "+99+");
}
