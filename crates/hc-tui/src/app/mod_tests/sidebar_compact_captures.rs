//! Offline `TestBackend` frame-buffer captures `(a)`–`(e)` verifying compact
//! sidebar layouts across baseline, search bar on/off, narrow, and multi-endpoint.
use super::agent_fixtures::has_header;
use super::endpoint_nav::pending_attach;
use super::*;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellWorktree};
use crate::config::AgentPanelSortConfig::Spaces;
use crate::sidebar::fixture::{agent, machine};
use hc_proto::terminal::Terminal as ProtoTerminal;
use std::path::PathBuf;
use std::time::Duration;

fn sample_agent(
    address: &str,
    name: Option<&str>,
    space: &str,
    tab: &str,
    status: &str,
    parent: Option<&str>,
    created_ms: u64,
) -> ProtoTerminal {
    let mut term = agent(address, status);
    term.name = name.map(str::to_owned);
    term.parent = parent.map(str::to_owned);
    term.created_ms = created_ms;
    if parent.is_none() {
        term.labels.insert("herdr.space".into(), space.into());
        term.labels.insert("herdr.tab".into(), tab.into());
    }
    term
}

fn capture_app(
    compact_sidebar: bool,
    sidebar_search_bar: bool,
    fold_features: bool,
    sidebar_width: u16,
    terms: Vec<ProtoTerminal>,
    machines: Vec<hc_proto::machine::MachineView>,
) -> App {
    let mut cfg = crate::config::Config::default();
    // The marks these layouts are described with.
    cfg.ui.status_indicators = crate::config::StatusIndicatorStyle::Dots;
    cfg.ui.agent_panel_sort = Spaces;
    cfg.ui.agent_panel_space_headers = true;
    cfg.ui.nest_worker_terminals = true;
    cfg.ui.fold_worker_helpers = fold_features;
    cfg.ui.fold_idle_agents = fold_features;
    cfg.ui.pinned_agents = fold_features;
    cfg.ui.compact_sidebar = compact_sidebar;
    cfg.ui.sidebar_search_bar = sidebar_search_bar;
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
    app.sidebar_width = sidebar_width;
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
        .map(|term| term.address.clone());
    app.refresh_projection();
    app
}

fn render_slice(app: &mut App, w: u16, h: u16, cols: usize, now: Instant) -> Vec<String> {
    app.area = (w, h);
    let backend = TestBackend::new(w, h);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(app, frame, now)).unwrap();
    screen_lines(terminal.backend())
        .into_iter()
        .map(|line| {
            line.chars()
                .take(cols)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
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
    app.refresh_projection();
    app.focused = Some(target_id.into());
    Instant::now()
}

fn inject_worktree_hierarchy(app: &mut App, main_label: &str, linked_label: &str) {
    let ws = &mut app.projection.snapshot.workspaces;
    if let Some(main_ws) = ws.iter_mut().find(|w| w.label == main_label) {
        main_ws.branch = Some("main".into());
        main_ws.worktree = Some(ClientShellWorktree {
            key: "repo".into(),
            label: "main".into(),
            is_linked_worktree: false,
        });
    }
    if let Some(linked) = ws.iter_mut().find(|w| w.label == linked_label) {
        linked.custom_label = false;
        linked.branch = Some(format!("worktree/{linked_label}"));
        linked.worktree = Some(ClientShellWorktree {
            key: "repo".into(),
            label: linked_label.into(),
            is_linked_worktree: true,
        });
    }
    app.projection.endpoints[0].snapshot = Some(Box::new(app.projection.snapshot.clone()));
}

#[tokio::test]
async fn capture_phase3_compact_sidebar_modes_a_to_e() {
    // (a) Baseline desktop (compact_sidebar = false, all opt-in flags off), 24x30.
    let base_terms = vec![
        sample_agent("t1", Some("lead"), "acme-shop", "build", "working", None, 0),
        sample_agent(
            "t2",
            Some("helper-a"),
            "acme-shop",
            "",
            "idle",
            Some("t1"),
            1,
        ),
        sample_agent(
            "t3",
            Some("helper-b"),
            "acme-shop",
            "",
            "blocked",
            Some("t1"),
            2,
        ),
        sample_agent("t4", None, "api-server", "tab", "idle", None, 3),
    ];
    let t0 = Instant::now();
    let mut a = capture_app(false, false, false, 24, base_terms.clone(), vec![]);
    let cap_a = render_slice(&mut a, 80, 30, 24, t0);
    println!(
        "=== CAPTURE (a) Baseline (24x30) ===\n{}\n",
        cap_a.join("\n")
    );
    assert!(cap_a[0].contains("spaces") && cap_a[0].contains("v"));
    assert!(!cap_a[0].contains("/ Search"));

    // (b) Compact + sidebar_search_bar = true composed with fold_worker_helpers,
    //     fold_idle_agents, and pinned_agents, 28x30.
    let b_terms = vec![
        sample_agent("t1", Some("lead"), "acme-shop", "build", "idle", None, 0),
        sample_agent(
            "t2",
            Some("helper-a"),
            "acme-shop",
            "",
            "idle",
            Some("t1"),
            1,
        ),
        sample_agent(
            "t3",
            Some("helper-b"),
            "acme-shop",
            "",
            "blocked",
            Some("t1"),
            2,
        ),
        sample_agent("p1", Some("deploy"), "auth-flow", "web", "working", None, 3),
        sample_agent("t4", None, "api-server", "tab", "idle", None, 4),
    ];
    let mut b = capture_app(true, true, true, 28, b_terms, vec![]);
    b.shell_state.pinned_agents.insert("p1".into());
    b.update_latest = Some("9.9.9".into());
    let stamped_b = stamp_transition(&mut b, "t1", "working");
    inject_worktree_hierarchy(&mut b, "acme-shop", "auth-flow");
    let cap_b = render_slice(&mut b, 80, 30, 28, stamped_b + Duration::from_secs(300));
    let body_b = cap_b.join("\n");
    println!("=== CAPTURE (b) Compact + search bar + folds/pinned (28x30) ===\n{body_b}\n");
    assert!(
        cap_b[0].starts_with(" / Search")
            && cap_b[0].contains("prefix+g")
            && cap_b[0].trim_end_matches('│').ends_with('«'),
        "{:?}",
        cap_b[0]
    );
    assert!(cap_b[1].starts_with(" spaces") && cap_b[1].contains('+'));
    assert!(body_b.contains("acme-shop") && body_b.contains("main") && body_b.contains('▾'));
    assert!(body_b.contains("├ auth-flow") || body_b.contains("└ auth-flow"));
    assert!(body_b.contains("agents 5") && body_b.contains("1 blocked"));
    assert!(has_header(&body_b, "pinned", "▾") && body_b.contains("auth-flow · web"));
    assert!(body_b.contains("+1 helper") && body_b.contains("5m") && body_b.contains("helper-b"));
    assert!(has_header(&body_b, "idle", "1 ▸"));
    assert!(cap_b[29].starts_with(" Local") && cap_b[29].contains("● menu"));

    // (c) Compact + sidebar_search_bar = false with M == 0, 26x30.
    let c_terms = vec![
        sample_agent("t1", Some("lead"), "acme-shop", "build", "working", None, 0),
        sample_agent(
            "t2",
            Some("helper-a"),
            "acme-shop",
            "",
            "idle",
            Some("t1"),
            1,
        ),
        sample_agent("t4", None, "api-server", "tab", "idle", None, 2),
    ];
    let mut c = capture_app(true, false, true, 26, c_terms, vec![]);
    let cap_c = render_slice(&mut c, 80, 30, 26, t0);
    let body_c = cap_c.join("\n");
    println!("=== CAPTURE (c) Compact plain header, M == 0 (26x30) ===\n{body_c}\n");
    assert!(!cap_c[0].contains("/ Search"));
    assert!(cap_c[0].contains("spaces") && cap_c[0].contains("+ «"));
    assert!(body_c.contains("agents 3") && !body_c.contains("blocked"));
    assert!(cap_c[29].starts_with(" Local") && cap_c[29].contains("menu"));

    // (d) Multi-endpoint Compact (26x30).
    let multi_terms = vec![
        sample_agent("t1", None, "acme-shop", "tab", "working", None, 0),
        sample_agent("host-a/t2", None, "remote-api", "tab", "blocked", None, 1),
        sample_agent("host-b/t3", None, "staging-box", "tab", "idle", None, 2),
    ];
    let mut d = capture_app(
        true,
        true,
        true,
        26,
        multi_terms,
        vec![
            machine("host-a", "connected"),
            machine("host-b", "unreachable"),
        ],
    );
    d.projection.active_endpoint_id = ClientEndpointId::Remote("host-a".into());
    d.area = (80, 30);
    let d_backend_owner = TestBackend::new(80, 30);
    let mut d_term = Terminal::new(d_backend_owner).unwrap();
    d_term.draw(|frame| draw::draw(&mut d, frame, t0)).unwrap();
    let cap_d: Vec<String> = screen_lines(d_term.backend())
        .into_iter()
        .map(|line| {
            line.chars()
                .take(26)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect();
    let body_d = cap_d.join("\n");
    println!("=== CAPTURE (d) Multi-endpoint compact (26x30) ===\n{body_d}\n");
    assert!(cap_d[1].contains("machines") && cap_d[1].contains('+'));
    assert!(body_d.contains("Local") && body_d.contains("host-a") && body_d.contains("host-b"));
    assert!(body_d.contains("· unreachable"));
    assert!(body_d.contains("agents 3") && body_d.contains("1 blocked"));
    assert!(cap_d[29].starts_with(" host-a") && cap_d[29].contains("menu"));
    let staging_y = cap_d
        .iter()
        .position(|line| line.contains("staging-box"))
        .expect("stale remote space rendered") as u16;
    let staging_x = cap_d[staging_y as usize]
        .find("staging-box")
        .expect("staging-box label x") as u16;
    let stale_cell = &d_term.backend().buffer()[(staging_x, staging_y)];
    assert_eq!(stale_cell.fg, d.shell.palette.overlay0);
    assert!(stale_cell.modifier.contains(ratatui::style::Modifier::DIM));

    // (e) Narrow Compact (compact_sidebar = true, sidebar_search_bar = true), 18x24.
    let narrow_terms = vec![
        sample_agent(
            "t1",
            Some("lead"),
            "very-long-workspace-name",
            "build",
            "working",
            None,
            0,
        ),
        sample_agent(
            "t2",
            Some("helper-a"),
            "very-long-workspace-name",
            "",
            "idle",
            Some("t1"),
            1,
        ),
        sample_agent(
            "t4",
            None,
            "feat-long-worktree-branch",
            "tab",
            "idle",
            None,
            2,
        ),
        sample_agent("t3", None, "api-server", "tab", "blocked", None, 3),
    ];
    let mut e = capture_app(true, true, true, 18, narrow_terms, vec![]);
    inject_worktree_hierarchy(
        &mut e,
        "very-long-workspace-name",
        "feat-long-worktree-branch",
    );
    let cap_e = render_slice(&mut e, 80, 24, 18, t0);
    let body_e = cap_e.join("\n");
    println!("=== CAPTURE (e) Narrow compact (18x24) ===\n{body_e}\n");
    assert!(
        cap_e[0].starts_with(" / Search")
            && !cap_e[0].contains("prefix+g")
            && cap_e[0].trim_end_matches('│').ends_with('«'),
        "{:?}",
        cap_e[0]
    );
    assert!(body_e.contains('…'));
    let narrow_ws = cap_e
        .iter()
        .find(|line| line.contains("very-l…") && line.contains('▾'))
        .expect("truncated space keeps worktree chevron and dot");
    assert!(
        narrow_ws.contains('…') && narrow_ws.trim_end_matches('│').ends_with('●'),
        "{narrow_ws:?}"
    );
    assert!(body_e.contains("▸ +1 helper"));
    let narrow_agent = cap_e
        .iter()
        .find(|line| line.contains("api-server ·"))
        .expect("narrow agent truncates tab while keeping dot");
    assert!(
        narrow_agent.contains('…') && narrow_agent.trim_end_matches('│').ends_with('●'),
        "{narrow_agent:?}"
    );
    assert!(cap_e[23].starts_with(" Local") && cap_e[23].contains("menu"));
}
