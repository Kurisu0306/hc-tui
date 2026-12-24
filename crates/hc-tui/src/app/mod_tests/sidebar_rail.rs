//! End-to-end App integration tests for Phase 5 folded sidebar rail (`[ui] sidebar_collapsed_mode`).
use super::endpoint_nav::pending_attach;
use super::worker_fixture::{opened, press};
use super::*;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellWorktree};
use crate::config::AgentPanelSortConfig::Spaces;
use crate::config::{SidebarCollapsedModeConfig, SpaceIdentityMarkStyle};
use crate::sidebar::fixture::{agent, machine};
use hc_proto::terminal::Terminal;
use ratatui::layout::Rect;
use std::path::PathBuf;

pub(super) fn rail_term(
    addr: &str,
    name: &str,
    space: &str,
    status: &str,
    parent: Option<&str>,
    ms: u64,
) -> Terminal {
    let mut term = agent(addr, status);
    term.name = Some(name.into());
    term.parent = parent.map(str::to_owned);
    term.created_ms = ms;
    if !space.is_empty() || parent.is_none() {
        term.labels.insert("herdr.space".into(), space.into());
        term.labels.insert("herdr.tab".into(), "tab".into());
    }
    term
}

pub(super) fn rail_app(
    compact_sidebar: bool,
    mode: SidebarCollapsedModeConfig,
    marks: SpaceIdentityMarkStyle,
    nest_workers: bool,
    terms: Vec<Terminal>,
    machines: Vec<hc_proto::machine::MachineView>,
) -> App {
    let mut cfg = crate::config::Config::default();
    cfg.ui.agent_panel_sort = Spaces;
    cfg.ui.agent_panel_space_headers = true;
    cfg.ui.compact_sidebar = compact_sidebar;
    cfg.ui.sidebar_collapsed_mode = mode;
    cfg.ui.space_identity_marks = marks;
    cfg.ui.nest_worker_terminals = nest_workers;
    cfg.ui.fold_worker_helpers = true;
    cfg.ui.fold_idle_agents = true;
    cfg.ui.pinned_agents = true;
    cfg.ui.mobile_width_threshold = 4;
    let live = cfg.live_keybinds();
    let shell = crate::chrome::ClientShellConfig::from_config(&cfg, None, None, PathBuf::new());
    let (accepted, _rx) = mpsc::channel(8);
    let (rpc, sub) = crate::testcore::openers(accepted);
    let watcher = Watcher::with_openers(
        rpc,
        sub,
        hc_proto::watch::WatchParams {
            traversal: Some(crate::project::agent_traversal),
            ..hc_proto::watch::WatchParams::default()
        },
    );
    let mut app = App::new(
        watcher,
        Arc::new(|_| Box::pin(std::future::pending())),
        live,
        shell,
        Arc::new(Probe::default()),
    );
    app.area = (80, 24);
    app.sidebar_width = 24;
    app.shell_state.sidebar_collapsed = true;
    pending_attach(&mut app);
    let mut view = View {
        link: hc_proto::watch::Link::Online,
        rpc: hc_proto::watch::Link::Online,
        core: Some(hc_proto::hello::CoreInfo {
            id: "id-local".into(),
            name: "local".into(),
            hostname: None,
        }),
        machines: Some(machines),
        ..Default::default()
    };
    view.inventory_mut().replace(1, terms);
    app.view = view;
    app.focused = app
        .view
        .inventory
        .terminals()
        .values()
        .next()
        .map(|t| t.address.clone());
    app.refresh_projection();
    app
}

fn attach_worktree(app: &mut App, main_label: &str, child_label: &str) {
    let ws = &mut app.projection.snapshot.workspaces;
    if let Some(main_ws) = ws.iter_mut().find(|w| w.label == main_label) {
        main_ws.worktree = Some(ClientShellWorktree {
            key: "wt-1".into(),
            label: "main".into(),
            is_linked_worktree: false,
        });
    }
    if let Some(child_ws) = ws.iter_mut().find(|w| w.label == child_label) {
        child_ws.worktree = Some(ClientShellWorktree {
            key: "wt-1".into(),
            label: child_label.into(),
            is_linked_worktree: true,
        });
    }
    app.projection.endpoints[0].snapshot = Some(Box::new(app.projection.snapshot.clone()));
}

#[tokio::test]
async fn rail_applies_regardless_of_compact_sidebar_and_expands_back() {
    let terms = vec![
        rail_term("t1", "lead", "acme-shop", "working", None, 0),
        rail_term("t2", "helper", "", "blocked", Some("t1"), 1),
        rail_term("t3", "api", "core-api", "idle", None, 2),
    ];
    let mut off = rail_app(
        false,
        SidebarCollapsedModeConfig::Rail,
        SpaceIdentityMarkStyle::None,
        true,
        terms.clone(),
        vec![],
    );
    let mut on = rail_app(
        true,
        SidebarCollapsedModeConfig::Rail,
        SpaceIdentityMarkStyle::None,
        true,
        terms,
        vec![],
    );

    let buf_off = draw_to(&mut off, 80, 24);
    let buf_on = draw_to(&mut on, 80, 24);
    assert_eq!(buf_off.buffer(), buf_on.buffer());
    assert_eq!(off.hit_map.sidebar_toggle, Rect::new(0, 0, 4, 1));
    assert_eq!(buf_off.buffer()[(4, 0)].symbol(), "│");
    assert_eq!(off.hit_map.workspaces[0].rect.width, 4);

    // Expanding restores non-compact vs compact sidebar respectively; re-collapsing returns to rail.
    let off_tog = off.hit_map.sidebar_toggle;
    let on_tog = on.hit_map.sidebar_toggle;
    press(&mut off, off_tog);
    press(&mut on, on_tog);
    assert!(!off.shell_state.sidebar_collapsed && !on.shell_state.sidebar_collapsed);
    let exp_off = draw_to(&mut off, 80, 24);
    let exp_on = draw_to(&mut on, 80, 24);
    assert!(screen_lines(&exp_off)[0].contains("spaces"));
    assert!(screen_lines(&exp_on)[23].starts_with(" Local"));
    assert_ne!(exp_off.buffer(), exp_on.buffer());

    let off_tog = off.hit_map.sidebar_toggle;
    let on_tog = on.hit_map.sidebar_toggle;
    press(&mut off, off_tog);
    press(&mut on, on_tog);
    assert!(off.shell_state.sidebar_collapsed && on.shell_state.sidebar_collapsed);
    assert_eq!(
        draw_to(&mut off, 80, 24).buffer(),
        draw_to(&mut on, 80, 24).buffer()
    );
}

#[tokio::test]
async fn rail_chrome_spaces_folds_workers_and_multi_endpoint_interactions() {
    let terms = vec![
        rail_term("t1", "lead", "acme-shop", "working", None, 0),
        rail_term("h1", "bwau-1", "", "blocked", Some("t1"), 1),
        rail_term("h2", "idle-h", "", "idle", Some("t1"), 2),
        rail_term("p1", "pin-a", "pinned-s", "working", None, 3),
        rail_term("c1", "child-wt", "docs-site", "working", None, 4),
        rail_term("f1", "fold-sp", "core-api", "working", None, 5),
        rail_term("i1", "idle-leaf", "ops-kit", "idle", None, 6),
    ];
    let mut app = rail_app(
        false,
        SidebarCollapsedModeConfig::Rail,
        SpaceIdentityMarkStyle::Letter,
        true,
        terms,
        vec![],
    );
    app.shell_state.pinned_agents.insert("p1".into());
    app.shell_state
        .collapsed_agent_spaces
        .insert("space:8:core-api".into());
    attach_worktree(&mut app, "acme-shop", "docs-site");

    let mut rpc_rx = super::floats::operations(&mut app);
    let backend = draw_to(&mut app, 32, 28);
    let pal_green = app.shell.palette.green;

    // `/` opens Navigator, `+` queues new workspace RPC.
    let search_rect = app.hit_map.extra.sidebar_search.unwrap();
    press(&mut app, search_rect);
    assert!(app.navigator.is_some());
    app.navigator = None;
    let plus = app.hit_map.new_workspace;
    assert_eq!(backend.buffer()[(2, plus.y)].symbol(), "+");
    press(&mut app, plus);
    tokio::task::yield_now().await;
    assert!(rpc_rx.try_recv().is_ok());

    // Linked worktree child workspace renders tree connector & clicking focuses workspace.
    let wt_hit = app
        .hit_map
        .workspaces
        .iter()
        .find(|w| w.workspace_id == "space:9:docs-site")
        .unwrap()
        .clone();
    assert!(matches!(
        backend.buffer()[(1, wt_hit.rect.y)].symbol(),
        "├" | "└"
    ));
    press(&mut app, wt_hit.rect);
    assert_eq!(app.focused.as_deref(), Some("c1"));
    draw_to(&mut app, 32, 28);

    // Toggle collapsed space header, pinned group header, idle group header, and helper summary.
    let space_hdr = app.hit_map.extra.agent_space_headers[0].0;
    assert_eq!(backend.buffer()[(0, space_hdr.y)].symbol(), "▸");
    press(&mut app, space_hdr);
    assert!(
        !app.shell_state
            .collapsed_agent_spaces
            .contains("space:8:core-api")
    );

    let pin_hdr = app.hit_map.extra.agent_pinned_header.unwrap();
    press(&mut app, pin_hdr);
    assert_eq!(app.shell_state.agent_pinned_group_expanded, Some(false));
    press(&mut app, pin_hdr);
    assert_eq!(app.shell_state.agent_pinned_group_expanded, Some(true));

    let idle_hdr = app.hit_map.extra.agent_idle_header.unwrap();
    press(&mut app, idle_hdr);
    assert_eq!(app.shell_state.agent_idle_group_expanded, Some(true));

    let sum_rect = app.hit_map.extra.agent_helper_summaries[0].0;
    press(&mut app, sum_rect);
    assert!(app.shell_state.expanded_agent_helpers.contains("t1"));

    // Nested worker opens popup (`├`/`└`); flat worker mode shows space mark instead of connector.
    draw_to(&mut app, 32, 28);
    let h2_rect = app
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "h2")
        .unwrap()
        .0;
    let h2_buf = draw_to(&mut app, 32, 28);
    assert!(matches!(
        h2_buf.buffer()[(1, h2_rect.y)].symbol(),
        "├" | "└"
    ));
    press(&mut app, h2_rect);
    assert_eq!(opened(&app), Some("h2"));
    draw_to(&mut app, 32, 28);

    let f1_rect = app
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "f1")
        .unwrap()
        .0;
    press(&mut app, f1_rect);
    assert!(opened(&app).is_none());
    assert_eq!(app.focused.as_deref(), Some("f1"));

    let flat_terms = vec![
        rail_term("t1", "lead", "acme-shop", "working", None, 0),
        rail_term("h1", "bwau-1", "acme-shop", "blocked", Some("t1"), 1),
    ];
    let mut flat = rail_app(
        false,
        SidebarCollapsedModeConfig::Rail,
        SpaceIdentityMarkStyle::None,
        false,
        flat_terms,
        vec![],
    );
    let flat_buf = draw_to(&mut flat, 32, 24);
    let fh1 = flat
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "h1")
        .unwrap()
        .0;
    assert_eq!(flat_buf.buffer()[(1, fh1.y)].symbol(), "A");
    assert_eq!(flat_buf.buffer()[(1, fh1.y)].bg, pal_green);

    // Multi-endpoint machine collapse toggle and workspace endpoint switch.
    let multi_terms = vec![
        rail_term("t1", "local-a", "acme-shop", "working", None, 0),
        rail_term("host-a/t2", "rem-a", "core-api", "blocked", None, 1),
    ];
    let mut multi = rail_app(
        false,
        SidebarCollapsedModeConfig::Rail,
        SpaceIdentityMarkStyle::Letter,
        true,
        multi_terms,
        vec![machine("host-a", "connected")],
    );
    draw_to(&mut multi, 32, 24);
    let rem_id = ClientEndpointId::Remote("host-a".into());
    let mach_hit = multi
        .hit_map
        .machines
        .iter()
        .find(|m| m.endpoint_id == rem_id)
        .unwrap()
        .clone();
    press(&mut multi, mach_hit.collapse_toggle);
    assert!(multi.shell_state.collapsed_endpoints.contains(&rem_id));
    press(&mut multi, mach_hit.collapse_toggle);
    draw_to(&mut multi, 32, 24);
    let rem_ws = multi
        .hit_map
        .workspaces
        .iter()
        .find(|w| w.endpoint_id == rem_id)
        .unwrap()
        .clone();
    press(&mut multi, rem_ws.rect);
    assert_eq!(multi.projection.active_endpoint_id, rem_id);
}

pub(super) fn draw_rail_dragged(
    app: &mut App,
    w: u16,
    h: u16,
    dragged_id: &str,
) -> (ratatui::buffer::Buffer, crate::chrome::render::ShellHitMap) {
    let mut buf = ratatui::buffer::Buffer::empty(Rect::new(0, 0, w, h));
    let layout = app.shell.layout_config().layout(w, h, true, 1, h);
    let diag = crate::chrome::render::MachineDiagnostics;
    let state = crate::chrome::render::ShellRenderState {
        machine_diagnostics: &diag,
        endpoints: &app.projection.endpoints,
        active_endpoint_id: &app.projection.active_endpoint_id,
        collapsed_endpoints: &app.shell_state.collapsed_endpoints,
        collapsed_groups: &app.shell_state.collapsed_groups,
        remote_collapsed_groups: &app.shell_state.remote_collapsed_groups,
        agent_folds: crate::chrome::agent_folds::AgentFolds {
            local: &app.shell_state.collapsed_agent_spaces,
            remote: &app.shell_state.remote_collapsed_agent_spaces,
            expanded_helpers_local: &app.shell_state.expanded_agent_helpers,
            expanded_helpers_remote: &app.shell_state.remote_expanded_agent_helpers,
            idle_expanded: false,
            pinned_local: &app.shell_state.pinned_agents,
            pinned_remote: &app.shell_state.remote_pinned_agents,
            pinned_expanded: true,
        },
        workspace_scroll: &mut app.shell_state.workspace_scroll,
        agent_scroll: &mut app.shell_state.agent_scroll,
        tab_scroll: &mut app.shell_state.tab_scroll,
        reveal_focused_workspace: &mut app.shell_state.reveal_focused_workspace,
        reveal_focused_tab: &mut app.shell_state.reveal_focused_tab,
        reveal_focused_agent: &mut app.shell_state.reveal_focused_agent,
        active_worker_popup: None,
        sidebar_collapsed: true,
        sidebar_section_split: 0.5,
        tab_drag_insert_index: None,
        selected_workspace_id: None,
        reveal_navigation_workspace: &mut app.shell_state.reveal_navigation_workspace,
        dragged_workspace_id: Some(dragged_id),
        workspace_drop_indicator_row: None,
        update_badge: crate::chrome::render::UpdateBadge::None,
        compact: crate::chrome::sidebar_compact::CompactRenderContext::default(),
    };
    let hits = crate::chrome::render::render_shell(
        &mut buf,
        layout,
        &app.projection.snapshot,
        &app.shell,
        state,
    );
    (buf, hits)
}
