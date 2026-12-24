//! Deterministic offline TestBackend captures (a)-(e) for Phase 5 folded rail mode.
use super::endpoint_nav::pending_attach;
use super::*;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellWorktree};
use crate::chrome::workspace::workspace_selection_background;
use crate::config::AgentPanelSortConfig::Spaces;
use crate::config::{SidebarCollapsedModeConfig, SpaceIdentityMarkStyle};
use crate::sidebar::fixture::{agent, machine};
use hc_proto::terminal::Terminal;
use ratatui::style::Modifier;
use std::path::PathBuf;

fn cap_term(
    addr: &str,
    name: Option<&str>,
    space: &str,
    status: &str,
    parent: Option<&str>,
    ms: u64,
) -> Terminal {
    let mut term = agent(addr, status);
    term.name = name.map(str::to_owned);
    term.parent = parent.map(str::to_owned);
    term.created_ms = ms;
    if !space.is_empty() || parent.is_none() {
        term.labels.insert("herdr.space".into(), space.into());
        term.labels.insert("herdr.tab".into(), "tab".into());
    }
    term
}

fn capture_rail_app(
    compact_sidebar: bool,
    mode: SidebarCollapsedModeConfig,
    marks: SpaceIdentityMarkStyle,
    terms: Vec<Terminal>,
    machines: Vec<hc_proto::machine::MachineView>,
) -> App {
    let mut cfg = crate::config::Config::default();
    cfg.ui.agent_panel_sort = Spaces;
    cfg.ui.agent_panel_space_headers = true;
    cfg.ui.compact_sidebar = compact_sidebar;
    cfg.ui.sidebar_collapsed_mode = mode;
    cfg.ui.space_identity_marks = marks;
    cfg.ui.nest_worker_terminals = true;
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
    app.area = (32, 24);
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
    app.focused = Some("t1".into());
    app.refresh_projection();
    app
}

fn attach_worktree(app: &mut App, main_label: &str, linked_label: &str) {
    let ws = &mut app.projection.snapshot.workspaces;
    if let Some(main_ws) = ws.iter_mut().find(|w| w.label == main_label) {
        main_ws.worktree = Some(ClientShellWorktree {
            key: "repo".into(),
            label: "main".into(),
            is_linked_worktree: false,
        });
    }
    if let Some(child_ws) = ws.iter_mut().find(|w| w.label == linked_label) {
        child_ws.worktree = Some(ClientShellWorktree {
            key: "repo".into(),
            label: linked_label.into(),
            is_linked_worktree: true,
        });
    }
    app.projection.endpoints[0].snapshot = Some(Box::new(app.projection.snapshot.clone()));
}

fn single_terms() -> Vec<Terminal> {
    vec![
        cap_term("t1", Some("lead"), "acme-shop", "working", None, 0),
        cap_term("h1", Some("bwau-1"), "", "blocked", Some("t1"), 1),
        cap_term("h2", Some("helper-2"), "", "idle", Some("t1"), 2),
        cap_term("p1", Some("pin-api"), "core-api", "blocked", None, 3),
        cap_term("c1", Some("auth-wt"), "auth-flow", "working", None, 4),
        cap_term("f1", Some("fold-sp"), "docs-site", "working", None, 5),
        cap_term("i1", Some("idle-ops"), "ops-kit", "idle", None, 6),
    ]
}

#[tokio::test]
async fn capture_phase5_rail_modes_a_to_e() {
    // (a) Baseline collapsed `"compact"` (4-col strip, 20x24).
    let mut a = capture_rail_app(
        false,
        SidebarCollapsedModeConfig::Compact,
        SpaceIdentityMarkStyle::None,
        single_terms(),
        vec![],
    );
    a.area = (20, 24);
    let buf_a = draw_to(&mut a, 20, 24);
    let lines_a = screen_lines(&buf_a);
    println!(
        "=== CAPTURE (a) Baseline collapsed compact (20x24) ===\n{}\n",
        lines_a.join("\n")
    );
    assert_eq!(buf_a.buffer()[(3, 0)].symbol(), "│");
    assert_eq!(
        a.hit_map.sidebar_toggle,
        ratatui::layout::Rect::new(1, 23, 1, 1)
    );
    assert_eq!(buf_a.buffer()[(1, 23)].symbol(), "»");

    // (b) Single-endpoint rail with default marks (`"none"` -> letter), 20x30.
    // Reuse `row.levels` from `agent_helper_folds.rs`: peeking `h1` sits above sibling `▸+1`,
    // so it emits `├` (has_next_sibling = true).
    let mut b = capture_rail_app(
        false,
        SidebarCollapsedModeConfig::Rail,
        SpaceIdentityMarkStyle::None,
        single_terms(),
        vec![],
    );
    b.area = (20, 30);
    b.update_latest = Some("9.9.9".into());
    b.shell_state.pinned_agents.insert("p1".into());
    b.shell_state
        .collapsed_agent_spaces
        .insert("docs-site".into());
    attach_worktree(&mut b, "acme-shop", "auth-flow");
    let buf_b = draw_to(&mut b, 20, 30);
    let lines_b = screen_lines(&buf_b);
    println!(
        "=== CAPTURE (b) Single-endpoint rail default letter marks (20x30) ===\n{}\n",
        lines_b.join("\n")
    );
    let pal_b = &b.shell.palette;
    assert_eq!(buf_b.buffer()[(4, 0)].symbol(), "│");
    assert_eq!(buf_b.buffer()[(2, 0)].symbol(), "»");
    assert_eq!(buf_b.buffer()[(2, 1)].symbol(), "/");
    assert_eq!(buf_b.buffer()[(2, 29)].symbol(), "≡");
    assert_eq!(buf_b.buffer()[(2, 29)].fg, pal_b.accent);
    assert!(lines_b.iter().any(|l| l.starts_with(" 2!")));
    let idle_hdr = b
        .hit_map
        .extra
        .agent_idle_header
        .expect("collapsed idle group header visible inside 20x30 agent_body");
    assert!(
        b.hit_map
            .agent_body
            .contains(ratatui::layout::Position::new(idle_hdr.x, idle_hdr.y))
    );
    assert_eq!(buf_b.buffer()[(0, idle_hdr.y)].symbol(), "▸");
    assert_eq!(buf_b.buffer()[(1, idle_hdr.y)].symbol(), "○");
    assert_eq!(buf_b.buffer()[(2, idle_hdr.y)].symbol(), "1");
    let lead_r = b
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "t1")
        .unwrap()
        .0;
    let helper_r = b
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "h1")
        .unwrap()
        .0;
    assert_eq!(buf_b.buffer()[(0, lead_r.y)].symbol(), "▏");
    assert_eq!(buf_b.buffer()[(0, lead_r.y)].fg, pal_b.accent);
    assert_ne!(buf_b.buffer()[(1, lead_r.y)].bg, pal_b.panel_bg);
    assert_ne!(buf_b.buffer()[(1, lead_r.y)].bg, pal_b.active_row_bg);
    assert_eq!(buf_b.buffer()[(2, lead_r.y)].symbol(), " ");
    assert_eq!(buf_b.buffer()[(1, helper_r.y)].symbol(), "├");
    assert_eq!(buf_b.buffer()[(2, helper_r.y)].symbol(), " ");

    // (c) Single-endpoint rail with `space_identity_marks = "color"`, expanded idle, collapsed agent space `▸▪`, 20x30.
    let mut c = capture_rail_app(
        true,
        SidebarCollapsedModeConfig::Rail,
        SpaceIdentityMarkStyle::Color,
        single_terms(),
        vec![],
    );
    c.area = (20, 30);
    c.shell_state.pinned_agents.insert("p1".into());
    c.shell_state.agent_idle_group_expanded = Some(true);
    c.shell_state
        .collapsed_agent_spaces
        .insert("docs-site".into());
    c.navigate_target = crate::chrome::navigate::navigation_target(
        &c.projection.endpoints,
        &ClientEndpointId::Local,
        "space:8:core-api",
    );
    attach_worktree(&mut c, "acme-shop", "auth-flow");
    let buf_c = draw_to(&mut c, 20, 30);
    let lines_c = screen_lines(&buf_c);
    println!(
        "=== CAPTURE (c) Single-endpoint rail color marks (20x30) ===\n{}\n",
        lines_c.join("\n")
    );
    let pal_c = &c.shell.palette;
    let core_ws = c
        .hit_map
        .workspaces
        .iter()
        .find(|w| w.workspace_id == "space:8:core-api")
        .unwrap()
        .rect;
    assert_eq!(buf_c.buffer()[(1, core_ws.y)].symbol(), "▪");
    assert_eq!(
        buf_c.buffer()[(1, core_ws.y)].bg,
        workspace_selection_background(pal_c)
    );
    assert_eq!(buf_c.buffer()[(2, core_ws.y)].symbol(), " ");
    let c_idle_hdr = c.hit_map.extra.agent_idle_header.unwrap();
    assert_eq!(buf_c.buffer()[(0, c_idle_hdr.y)].symbol(), "▾");
    assert_eq!(buf_c.buffer()[(1, c_idle_hdr.y)].symbol(), "○");
    let sp_hdr = c.hit_map.extra.agent_space_headers[0].0;
    assert_eq!(buf_c.buffer()[(0, sp_hdr.y)].symbol(), "▸");
    assert_eq!(buf_c.buffer()[(1, sp_hdr.y)].symbol(), "▪");

    // (d) Multi-endpoint rail with `"letter"` marks (Local + online `host-a` + unreachable `host-b !`), 20x30.
    let multi_terms = vec![
        cap_term("t1", Some("lead"), "acme-shop", "working", None, 0),
        cap_term("host-a/t2", Some("api-w"), "core-api", "blocked", None, 1),
        cap_term("host-b/t3", Some("ops-w"), "ops-kit", "working", None, 2),
    ];
    let mut d = capture_rail_app(
        false,
        SidebarCollapsedModeConfig::Rail,
        SpaceIdentityMarkStyle::Letter,
        multi_terms,
        vec![
            machine("host-a", "connected"),
            machine("host-b", "unreachable"),
        ],
    );
    d.area = (20, 30);
    let buf_d = draw_to(&mut d, 20, 30);
    let lines_d = screen_lines(&buf_d);
    println!(
        "=== CAPTURE (d) Multi-endpoint rail letter marks (20x30) ===\n{}\n",
        lines_d.join("\n")
    );
    let pal_d = &d.shell.palette;
    let host_b = ClientEndpointId::Remote("host-b".into());
    let host_b_hdr = d
        .hit_map
        .machines
        .iter()
        .find(|m| m.endpoint_id == host_b)
        .unwrap();
    assert_eq!(buf_d.buffer()[(3, host_b_hdr.rect.y)].symbol(), "!");
    let local_ws = d.hit_map.workspaces[0].rect;
    let local_ag = d
        .hit_map
        .endpoint_agents
        .iter()
        .find(|(_, ep, _)| *ep == ClientEndpointId::Local)
        .unwrap()
        .0;
    assert_eq!(buf_d.buffer()[(0, local_ag.y)].symbol(), "▏");
    assert_eq!(buf_d.buffer()[(0, local_ag.y)].fg, pal_d.accent);
    assert_eq!(buf_d.buffer()[(2, local_ag.y)].symbol(), " ");
    assert_eq!(
        (
            buf_d.buffer()[(1, local_ws.y)].symbol(),
            buf_d.buffer()[(1, local_ws.y)].fg,
            buf_d.buffer()[(1, local_ws.y)].bg,
        ),
        (
            buf_d.buffer()[(1, local_ag.y)].symbol(),
            buf_d.buffer()[(1, local_ag.y)].fg,
            buf_d.buffer()[(1, local_ag.y)].bg,
        )
    );
    let stale_row = d
        .hit_map
        .endpoint_agents
        .iter()
        .find(|(_, ep, _)| *ep == host_b)
        .unwrap()
        .0;
    assert_eq!(buf_d.buffer()[(3, stale_row.y)].fg, pal_d.overlay0);
    assert!(
        buf_d.buffer()[(3, stale_row.y)]
            .modifier
            .contains(Modifier::DIM)
    );
    assert_ne!(buf_d.buffer()[(1, stale_row.y)].bg, pal_d.panel_bg);

    // (e) Short terminal collapsed `"rail"` at 16x9.
    let mut e = capture_rail_app(
        false,
        SidebarCollapsedModeConfig::Rail,
        SpaceIdentityMarkStyle::Letter,
        single_terms(),
        vec![],
    );
    e.area = (16, 9);
    let buf_e = draw_to(&mut e, 16, 9);
    let lines_e = screen_lines(&buf_e);
    println!(
        "=== CAPTURE (e) Short terminal rail (16x9) ===\n{}\n",
        lines_e.join("\n")
    );
    for y in 0..9 {
        assert_eq!(buf_e.buffer()[(4, y)].symbol(), "│");
    }
    assert_eq!(buf_e.buffer()[(2, 0)].symbol(), "»");
    assert_eq!(buf_e.buffer()[(2, 1)].symbol(), "/");
    assert_eq!(buf_e.buffer()[(2, 8)].symbol(), "≡");
}
