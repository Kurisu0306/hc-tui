//! Deterministic offline `TestBackend` captures `(a)`–`(e)` for Phase 4 space identity marks.

use super::agent_fixtures::has_header;
use super::sidebar_space_marks::{build_app, inject_worktree, tabbed_agent};
use super::*;
use crate::chrome::snapshot::ClientEndpointId;
use crate::chrome::space_marks::space_identity_mark;
use crate::chrome::status::{AgentStatus, status_color, status_icon};
use crate::chrome::workspace::workspace_active_background;
use crate::config::SpaceIdentityMarkStyle;
use crate::sidebar::fixture::{agent, machine};
use hc_proto::terminal::Terminal as ProtoTerminal;
use ratatui::style::Modifier;
use std::time::Duration;

fn capture_app(
    compact_sidebar: bool,
    sidebar_search_bar: bool,
    fold_features: bool,
    mark_style: SpaceIdentityMarkStyle,
    sidebar_width: u16,
    terms: Vec<ProtoTerminal>,
    machines: Vec<hc_proto::machine::MachineView>,
) -> App {
    let mut app = build_app(terms, machines, |cfg| {
        // The marks these layouts are described with.
        cfg.ui.status_indicators = crate::config::StatusIndicatorStyle::Dots;
        cfg.ui.nest_worker_terminals = true;
        cfg.ui.fold_worker_helpers = fold_features;
        cfg.ui.fold_idle_agents = fold_features;
        cfg.ui.pinned_agents = fold_features;
        cfg.ui.compact_sidebar = compact_sidebar;
        cfg.ui.sidebar_search_bar = sidebar_search_bar;
        cfg.ui.space_identity_marks = mark_style;
    });
    app.sidebar_width = sidebar_width;
    app
}

fn draw_slice(
    app: &mut App,
    w: u16,
    h: u16,
    cols: usize,
    now: Instant,
) -> (ratatui::backend::TestBackend, Vec<String>) {
    app.area = (w, h);
    let backend = TestBackend::new(w, h);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(app, frame, now)).unwrap();
    let lines = screen_lines(terminal.backend())
        .into_iter()
        .map(|line| {
            line.chars()
                .take(cols)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect();
    (terminal.backend().clone(), lines)
}

fn stamp_transition(app: &mut App, target_id: &str, to_status: &str) -> Instant {
    let now = Instant::now();
    app.sync_agent_status_clock(now);
    let mut updated: Vec<_> = app.view.inventory.terminals().values().cloned().collect();
    if let Some(target) = updated.iter_mut().find(|term| term.address == target_id) {
        target.records.clear();
        target.status = agent(&target.address, to_status).status;
    }
    app.view.inventory_mut().replace(2, updated);
    app.focused = Some(target_id.into());
    app.refresh_projection();
    Instant::now()
}

fn single_endpoint_terms() -> Vec<ProtoTerminal> {
    vec![
        tabbed_agent("t1", Some("lead"), "acme-shop", "build", "idle", None, 0),
        tabbed_agent(
            "t2",
            Some("helper-a"),
            "acme-shop",
            "",
            "idle",
            Some("t1"),
            1,
        ),
        tabbed_agent(
            "t3",
            Some("helper-b"),
            "acme-shop",
            "",
            "blocked",
            Some("t1"),
            2,
        ),
        tabbed_agent("p1", Some("deploy"), "auth-flow", "web", "working", None, 3),
        tabbed_agent("t4", None, "api-server", "tab", "idle", None, 4),
    ]
}

#[tokio::test]
async fn capture_phase4_space_marks_modes_a_to_e() {
    let t0 = Instant::now();

    // (a) Baseline non-compact with space_identity_marks = "letter" (inert, 24x30).
    let mut a = capture_app(
        false,
        false,
        false,
        SpaceIdentityMarkStyle::Letter,
        24,
        single_endpoint_terms(),
        vec![],
    );
    let (a_buf, cap_a) = draw_slice(&mut a, 80, 30, 24, t0);
    println!(
        "=== CAPTURE (a) Baseline with letter config (inert) (24x30) ===\n{}\n",
        cap_a.join("\n")
    );
    assert!(cap_a[0].contains("spaces") && !cap_a[0].contains("/ Search"));
    for hit in &a.hit_map.workspaces {
        let c = &a_buf.buffer()[(hit.rect.x + 1, hit.rect.y)];
        assert!(
            c.symbol() == "●" || c.symbol() == "○",
            "expected baseline urgency dot, got {:?}",
            c.symbol()
        );
        assert!(
            c.bg == ratatui::style::Color::Reset
                || c.bg == workspace_active_background(&a.shell.palette, false),
            "unexpected mark fill on baseline row: {:?}",
            c.bg
        );
    }

    // (b) Compact + color marks composed with pinned, folded helper, folded idle, linked worktree, age 5m (28x30).
    let mut b = capture_app(
        true,
        true,
        true,
        SpaceIdentityMarkStyle::Color,
        28,
        single_endpoint_terms(),
        vec![],
    );
    b.shell_state.pinned_agents.insert("p1".into());
    let stamped_b = stamp_transition(&mut b, "t1", "working");
    inject_worktree(&mut b, "acme-shop", "auth-flow");
    let (b_buf, cap_b) = draw_slice(&mut b, 80, 30, 28, stamped_b + Duration::from_secs(300));
    let body_b = cap_b.join("\n");
    println!("=== CAPTURE (b) Compact + color marks (28x30) ===\n{body_b}\n");
    assert!(
        has_header(&body_b, "pinned", "▾") && body_b.contains("+1 helper") && body_b.contains("5m")
    );
    assert!(has_header(&body_b, "idle", "1 ▸"));
    let acme_mark = space_identity_mark(
        "acme-shop",
        &b.projection.snapshot.workspaces[0].workspace_id,
        SpaceIdentityMarkStyle::Color,
        &b.shell.palette,
    )
    .unwrap();
    let b_ws = b.hit_map.workspaces[0].rect;
    let b_ag = b
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "t1")
        .unwrap()
        .0;
    assert_eq!(b_buf.buffer()[(b_ws.x + 1, b_ws.y)].symbol(), "▪");
    assert_eq!(b_buf.buffer()[(b_ws.x + 1, b_ws.y)].fg, acme_mark.color);
    assert_ne!(b_buf.buffer()[(b_ws.x + 1, b_ws.y)].fg, b.shell.palette.red);
    assert_eq!(b_buf.buffer()[(b_ag.x + 1, b_ag.y)].symbol(), "▪");
    assert_eq!(b_buf.buffer()[(b_ag.x + 1, b_ag.y)].fg, acme_mark.color);

    // (c) Compact + letter marks on same fixture (focused chip bg/fg preserved, 28x30).
    let mut c = capture_app(
        true,
        true,
        true,
        SpaceIdentityMarkStyle::Letter,
        28,
        single_endpoint_terms(),
        vec![],
    );
    c.shell_state.pinned_agents.insert("p1".into());
    let stamped_c = stamp_transition(&mut c, "t1", "working");
    inject_worktree(&mut c, "acme-shop", "auth-flow");
    let (c_buf, cap_c) = draw_slice(&mut c, 80, 30, 28, stamped_c + Duration::from_secs(300));
    println!(
        "=== CAPTURE (c) Compact + letter marks (28x30) ===\n{}\n",
        cap_c.join("\n")
    );
    let c_pal = &c.shell.palette;
    let c_ws = c.hit_map.workspaces[0].rect;
    let c_ag = c
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "t1")
        .unwrap()
        .0;
    assert_eq!(c_buf.buffer()[(c_ws.x + 1, c_ws.y)].symbol(), "A");
    assert_eq!(c_buf.buffer()[(c_ws.x + 1, c_ws.y)].bg, c_pal.green);
    assert_eq!(c_buf.buffer()[(c_ws.x + 1, c_ws.y)].fg, c_pal.panel_bg);
    assert_eq!(
        c_buf.buffer()[(c_ws.x + 3, c_ws.y)].bg,
        workspace_active_background(c_pal, false)
    );
    assert_eq!(c_buf.buffer()[(c_ag.x + 1, c_ag.y)].symbol(), "A");
    assert_eq!(c_buf.buffer()[(c_ag.x + 1, c_ag.y)].bg, c_pal.green);
    assert_eq!(c_buf.buffer()[(c_ag.x + 1, c_ag.y)].fg, c_pal.panel_bg);
    assert_eq!(c_buf.buffer()[(c_ag.x + 3, c_ag.y)].bg, c_pal.active_row_bg);

    // (d) Multi-endpoint expanded panel + letter marks (26x30).
    let multi_terms = vec![
        tabbed_agent("t1", None, "acme-shop", "tab", "working", None, 0),
        tabbed_agent("host-a/t2", None, "remote-api", "tab", "blocked", None, 1),
        tabbed_agent("host-b/t3", None, "staging-box", "tab", "idle", None, 2),
    ];
    let mut d = capture_app(
        true,
        true,
        true,
        SpaceIdentityMarkStyle::Letter,
        26,
        multi_terms,
        vec![
            machine("host-a", "connected"),
            machine("host-b", "unreachable"),
        ],
    );
    d.projection.active_endpoint_id = ClientEndpointId::Remote("host-a".into());
    d.shell_state.agent_idle_group_expanded = Some(true);
    let (d_buf, cap_d) = draw_slice(&mut d, 80, 30, 26, t0);
    println!(
        "=== CAPTURE (d) Multi-endpoint compact + letter marks (26x30) ===\n{}\n",
        cap_d.join("\n")
    );
    let host_b = ClientEndpointId::Remote("host-b".into());
    let stale_ws = d
        .hit_map
        .workspaces
        .iter()
        .find(|h| h.endpoint_id == host_b)
        .unwrap()
        .rect;
    let stale_chip = &d_buf.buffer()[(stale_ws.x + 3, stale_ws.y)];
    assert_eq!(stale_chip.symbol(), "S");
    assert_eq!(stale_chip.fg, d.shell.palette.panel_bg);
    assert_eq!(stale_chip.bg, d.shell.palette.overlay0);
    assert!(stale_chip.modifier.contains(Modifier::DIM));

    let stale_ag = d
        .hit_map
        .endpoint_agents
        .iter()
        .find(|(_, ep, _)| ep == &host_b)
        .unwrap()
        .0;
    assert_eq!(d_buf.buffer()[(stale_ag.x + 1, stale_ag.y)].symbol(), "S");
    assert_eq!(
        d_buf.buffer()[(stale_ag.x + 1, stale_ag.y)].bg,
        d.shell.palette.overlay0
    );
    assert!(
        d_buf.buffer()[(stale_ag.x + 1, stale_ag.y)]
            .modifier
            .contains(Modifier::DIM)
    );

    // (e) Narrow 18-col compact + letter marks preserving chevrons and flush-right dot.
    let narrow_terms = vec![
        tabbed_agent(
            "t1",
            Some("lead"),
            "very-long-workspace-name",
            "build",
            "working",
            None,
            0,
        ),
        tabbed_agent(
            "t2",
            Some("helper-a"),
            "very-long-workspace-name",
            "",
            "blocked",
            Some("t1"),
            1,
        ),
        tabbed_agent(
            "t4",
            None,
            "feat-long-worktree-branch",
            "tab",
            "idle",
            None,
            2,
        ),
        tabbed_agent("t3", None, "api-server", "tab", "blocked", None, 3),
    ];
    let mut e = capture_app(
        true,
        true,
        true,
        SpaceIdentityMarkStyle::Letter,
        18,
        narrow_terms,
        vec![],
    );
    inject_worktree(
        &mut e,
        "very-long-workspace-name",
        "feat-long-worktree-branch",
    );
    let (e_buf, cap_e) = draw_slice(&mut e, 80, 24, 18, t0);
    println!(
        "=== CAPTURE (e) Narrow compact + letter marks (18x24) ===\n{}\n",
        cap_e.join("\n")
    );
    let e_ws = e.hit_map.workspaces[0].clone();
    let e_ws_dot = e_ws.rect.right() - 1;
    assert_eq!(e_buf.buffer()[(e_ws.rect.x + 1, e_ws.rect.y)].symbol(), "V");
    let (wt_toggle, _) = e_ws.group_toggle.unwrap();
    assert!(wt_toggle.x < e_ws_dot);
    assert_eq!(
        e_buf.buffer()[(e_ws_dot, e_ws.rect.y)].symbol(),
        status_icon(AgentStatus::Working, e.shell.status_indicators)
    );
    let e_ag = e
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "t1")
        .unwrap()
        .0;
    let e_ag_dot = e_ag.right() - 1;
    assert_eq!(e_buf.buffer()[(e_ag.x + 1, e_ag.y)].symbol(), "V");
    assert_eq!(
        e_buf.buffer()[(e_ag_dot, e_ag.y)].fg,
        status_color(AgentStatus::Working, &e.shell.palette)
    );
    assert!(e.hit_map.extra.agent_helper_toggles[0].0.x < e_ag_dot);
}
