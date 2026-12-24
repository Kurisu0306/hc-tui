//! End-to-end integration tests for Phase 3 compact space rows, agent rows,
//! honest monotonic elapsed age tracking, compact agents header, folding/pinning
//! composability, and narrow width truncation.
use super::agent_fixtures::has_header;
use super::endpoint_nav::pending_attach;
use super::worker_fixture::press;
use super::*;
use crate::chrome::snapshot::ClientEndpointId;
use crate::chrome::status::{AgentStatus, status_color};
use crate::config::AgentPanelSortConfig::{Priority, Spaces};
use crate::sidebar::fixture::{agent, machine};
use hc_proto::terminal::Terminal as ProtoTerminal;
use std::path::PathBuf;
use std::time::Duration;

fn tabbed_agent(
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

fn draw_at(app: &mut App, w: u16, h: u16, now: Instant) -> ratatui::backend::TestBackend {
    app.area = (w, h);
    let backend = TestBackend::new(w, h);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(app, frame, now)).unwrap();
    terminal.backend().clone()
}

fn base_compact_app(
    terms: Vec<ProtoTerminal>,
    machines: Vec<hc_proto::machine::MachineView>,
    configure: impl FnOnce(&mut crate::config::Config),
) -> App {
    let mut cfg = crate::config::Config::default();
    // The marks these layouts are described with.
    cfg.ui.status_indicators = crate::config::StatusIndicatorStyle::Dots;
    cfg.ui.agent_panel_sort = Spaces;
    cfg.ui.agent_panel_space_headers = true;
    cfg.ui.compact_sidebar = true;
    cfg.ui.sidebar_search_bar = true;
    configure(&mut cfg);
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
    app.area = (80, 30);
    app.sidebar_width = 26;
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
    app.refresh_projection();
    app
}

#[tokio::test]
async fn compact_space_rows_tree_worktree_strip_branch_and_chevron_toggle() {
    let mut app = base_compact_app(
        vec![
            tabbed_agent("t1", None, "acme-shop", "tab", "working", None, 0),
            tabbed_agent("t2", None, "feat-a", "tab", "idle", None, 1),
            tabbed_agent("t3", None, "hotfix-custom", "tab", "done", None, 2),
        ],
        vec![],
        |_| {},
    );
    app.focused = Some("t1".into());
    app.refresh_projection();

    // Inject worktree group hierarchy matching snapshot fields directly before draw.
    let ws = &mut app.projection.snapshot.workspaces;
    ws[0].branch = Some("main".into());
    ws[0].worktree = Some(crate::chrome::snapshot::ClientShellWorktree {
        key: "repo".into(),
        label: "main".into(),
        is_linked_worktree: false,
    });
    ws[1].custom_label = false;
    ws[1].branch = Some("worktree/auth-flow".into());
    ws[1].worktree = Some(crate::chrome::snapshot::ClientShellWorktree {
        key: "repo".into(),
        label: "auth-flow".into(),
        is_linked_worktree: true,
    });
    ws[2].custom_label = true;
    ws[2].label = "hotfix-custom".into();
    ws[2].branch = Some("bugfix".into());
    ws[2].worktree = Some(crate::chrome::snapshot::ClientShellWorktree {
        key: "repo".into(),
        label: "hotfix-custom".into(),
        is_linked_worktree: true,
    });
    app.projection.endpoints[0].snapshot = Some(Box::new(app.projection.snapshot.clone()));

    let backend = draw_to(&mut app, 80, 30);
    let lines = screen_lines(&backend);
    assert_eq!(app.hit_map.workspaces.len(), 3);
    assert_eq!(app.hit_map.workspaces[0].rect.height, 1);
    assert_eq!(
        app.hit_map.workspaces[1].rect.y,
        app.hit_map.workspaces[0].rect.bottom(),
        "row_gap = 0 keeps compact spaces consecutive"
    );

    let r0 = &lines[app.hit_map.workspaces[0].rect.y as usize];
    let r1 = &lines[app.hit_map.workspaces[1].rect.y as usize];
    let r2 = &lines[app.hit_map.workspaces[2].rect.y as usize];
    assert!(
        r0.contains("acme-shop") && r0.contains("main") && r0.contains('▾'),
        "{r0:?}"
    );
    assert!(
        r1.contains("├ auth-flow") && !r1.contains("worktree/"),
        "{r1:?}"
    );
    assert!(
        r2.contains("└ hotfix-custom") && r2.contains("bugfix"),
        "{r2:?}"
    );

    // Clicking parent chevron collapses the worktree children without panicking.
    let (toggle_rect, key) = app.hit_map.workspaces[0]
        .group_toggle
        .clone()
        .expect("parent group toggle emitted");
    assert_eq!(key, "repo");
    press(&mut app, toggle_rect);
    assert!(app.shell_state.collapsed_groups.contains("repo"));

    // Focused space uses square active fill across its hit rect.
    let r0_hit = app.hit_map.workspaces[0].rect;
    let focus_bg = backend.buffer()[(r0_hit.x, r0_hit.y)].bg;
    assert_eq!(focus_bg, app.shell.palette.active_row_bg);
}

#[tokio::test]
async fn compact_agent_rows_ignore_rows_2_compose_folds_pins_tabs_and_machines() {
    let terms = vec![
        tabbed_agent("t1", Some("lead"), "alpha", "build", "working", None, 0),
        tabbed_agent("t2", Some("worker-a"), "alpha", "", "idle", Some("t1"), 1),
        tabbed_agent(
            "t3",
            Some("worker-blk"),
            "alpha",
            "",
            "blocked",
            Some("t1"),
            2,
        ),
        tabbed_agent("t4", Some("test"), "alpha", "tests", "working", None, 3),
        tabbed_agent("t5", Some("quiet"), "ops", "shell", "idle", None, 4),
    ];
    let mut app = base_compact_app(terms, vec![], |cfg| {
        cfg.ui.sidebar.agents.row_gap = 2;
        cfg.ui.nest_worker_terminals = true;
        cfg.ui.fold_worker_helpers = true;
        cfg.ui.fold_idle_agents = true;
        cfg.ui.pinned_agents = true;
    });
    app.focused = Some("t1".into());
    app.shell_state.pinned_agents.insert("t1".into());
    app.refresh_projection();

    let backend = draw_to(&mut app, 80, 30);
    let lines = screen_lines(&backend);
    assert!(
        app.hit_map.agents.iter().all(|(r, _)| r.height == 1),
        "compact overrides agent_panel_rows=2 to 1 line"
    );
    let screen = lines.join("\n");
    assert!(screen.contains("agents 5") && screen.contains("1 blocked"));
    assert!(
        has_header(&screen, "pinned", "▾") && has_header(&screen, "idle", "1 ▸"),
        "{screen}"
    );
    assert!(screen.contains("+1 helper") && screen.contains("worker-blk"));
    assert!(screen.contains("alpha · build"));
    assert!(!screen.contains("alpha ·\n"));

    // Expanding helpers reveals `worker-a` and places chevron at dot_x - 2 with gap before dot.
    let (sum_rect, _, _) = app
        .hit_map
        .extra
        .agent_helper_summaries
        .iter()
        .find(|(_, _, id)| id == "t1")
        .cloned()
        .expect("helper summary row emitted");
    press(&mut app, sum_rect);
    let expanded_backend = draw_to(&mut app, 80, 30);
    assert!(
        screen_lines(&expanded_backend)
            .join("\n")
            .contains("worker-a")
    );
    let (toggle_rect, _, _) = app
        .hit_map
        .extra
        .agent_helper_toggles
        .iter()
        .find(|(_, _, id)| id == "t1")
        .cloned()
        .expect("parent helper chevron emitted");
    let t1_rect = app
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "t1")
        .unwrap()
        .0;
    assert_eq!(toggle_rect.x + 2, t1_rect.right().saturating_sub(1));
    press(&mut app, toggle_rect);
    let refolded = draw_to(&mut app, 80, 30);
    assert!(screen_lines(&refolded).join("\n").contains("+1 helper"));

    // Multi-endpoint ungrouped appends ` · <machine>`; grouped suppresses it.
    let mut ungrouped = base_compact_app(
        vec![
            tabbed_agent("t1", None, "alpha", "tab", "working", None, 0),
            tabbed_agent("host-a/t2", None, "beta", "tab", "working", None, 1),
        ],
        vec![machine("host-a", "connected")],
        |cfg| cfg.ui.agent_panel_sort = Priority,
    );
    ungrouped.sidebar_width = 30;
    let ug_screen = screen_lines(&draw_to(&mut ungrouped, 80, 30)).join("\n");
    assert!(
        ug_screen.contains("beta · tab · host-a") && ug_screen.contains("alpha · tab · Local"),
        "{ug_screen}"
    );

    let mut grouped = base_compact_app(
        vec![
            tabbed_agent("t1", None, "alpha", "tab", "working", None, 0),
            tabbed_agent("host-a/t2", None, "beta", "tab", "working", None, 1),
        ],
        vec![machine("host-a", "connected")],
        |cfg| cfg.ui.agent_panel_sort = Spaces,
    );
    grouped.sidebar_width = 30;
    let g_screen = screen_lines(&draw_to(&mut grouped, 80, 30)).join("\n");
    assert!(
        !g_screen.contains("· host-a") && !g_screen.contains("· Local"),
        "{g_screen}"
    );
}

#[tokio::test]
async fn honest_status_clock_and_age_display_and_header_actions() {
    let t0 = Instant::now();
    let mut app = base_compact_app(vec![], vec![], |_| {});

    // Pre-inventory view (generation == 0, seq == 0): clock must remain empty.
    app.view = View {
        link: hc_proto::watch::Link::Online,
        rpc: hc_proto::watch::Link::Online,
        core: Some(hc_proto::hello::CoreInfo {
            id: "id-local".into(),
            name: "local".into(),
            hostname: None,
        }),
        machines: Some(vec![]),
        ..Default::default()
    };
    app.sync_agent_status_clock(t0);
    assert_eq!(app.shell_state.agent_status_clock.len(), 0);

    // Cold attach at t0 discovers agent with since = None => no `<1m` shown.
    app.view.inventory_mut().replace(
        1,
        vec![tabbed_agent("t1", None, "alpha", "tab", "working", None, 0)],
    );
    app.refresh_projection();
    let cold = draw_at(&mut app, 80, 30, t0);
    assert_eq!(
        app.shell_state
            .agent_status_clock
            .status_since(&ClientEndpointId::Local, "t1"),
        Some((AgentStatus::Working, None))
    );
    let cold_row = &screen_lines(&cold)[app.hit_map.agents[0].0.y as usize];
    assert!(
        !cold_row.contains("<1m"),
        "cold attach omits age: {cold_row:?}"
    );

    // Transition Working -> Blocked at t1 stamps Some(t1).
    let t1 = t0 + Duration::from_secs(10);
    let mut blk = tabbed_agent("t1", None, "alpha", "tab", "blocked", None, 0);
    app.view.inventory_mut().replace(2, vec![blk.clone()]);
    app.refresh_projection();
    let b_now = draw_at(&mut app, 80, 30, t1);
    assert!(screen_lines(&b_now)[app.hit_map.agents[0].0.y as usize].contains("<1m"));

    // Unrelated refresh preserves original since (`t1`).
    blk.turn += 1;
    app.view.inventory_mut().replace(3, vec![blk.clone()]);
    app.refresh_projection();
    let b_5m = draw_at(&mut app, 80, 30, t1 + Duration::from_secs(300));
    assert!(screen_lines(&b_5m)[app.hit_map.agents[0].0.y as usize].contains("5m"));

    let b_2h = draw_at(&mut app, 80, 30, t1 + Duration::from_secs(7200));
    assert!(screen_lines(&b_2h)[app.hit_map.agents[0].0.y as usize].contains("2h"));

    let b_3d = draw_at(&mut app, 80, 30, t1 + Duration::from_secs(3 * 86_400));
    assert!(screen_lines(&b_3d)[app.hit_map.agents[0].0.y as usize].contains("3d"));

    // Agents header counts + blocked badge color + sort toggle click + filtered state.
    let head_y = app.hit_map.agent_sort_toggle.y;
    let head_line = &screen_lines(&b_3d)[head_y as usize];
    assert!(head_line.starts_with(" agents 1") && head_line.contains("1 blocked"));
    let bx = head_line.find("1 blocked").unwrap() as u16;
    assert_eq!(
        b_3d.buffer()[(bx, head_y)].fg,
        status_color(AgentStatus::Blocked, &app.shell.palette)
    );
    let sort_toggle = app.hit_map.agent_sort_toggle;
    press(&mut app, sort_toggle);
    assert_eq!(app.shell.agent_panel_sort, Priority);

    // Filtered header hides sort toggle and colors filter label in accent.
    app.projection.snapshot.agent_view_label = Some("blocked".into());
    app.projection.endpoints[0].snapshot = Some(Box::new(app.projection.snapshot.clone()));
    let filt = draw_at(&mut app, 80, 30, t1 + Duration::from_secs(30));
    let filt_line = &screen_lines(&filt)[head_y as usize];
    assert!(filt_line.starts_with(" blocked 1"));
    assert_eq!(filt.buffer()[(1, head_y)].fg, app.shell.palette.accent);
    assert!(app.hit_map.agent_sort_toggle.is_empty());

    // Narrow 18-col long name truncates cleanly without dot/age collision.
    app.projection.snapshot.agent_view_label = None;
    app.projection.snapshot.workspaces[0].label = "very-long-workspace-name".into();
    app.projection.endpoints[0].snapshot = Some(Box::new(app.projection.snapshot.clone()));
    app.sidebar_width = 18;
    let narrow = draw_at(&mut app, 80, 24, t1 + Duration::from_secs(300));
    let n_row = &screen_lines(&narrow)[app.hit_map.agents[0].0.y as usize];
    assert!(n_row.contains("… 5m ●"), "{n_row:?}");

    // Core reconnect resets clock so stale ages vanish until next transition.
    app.view.core.as_mut().unwrap().id = "id-local-2".into();
    app.refresh_projection();
    let reconnected = draw_at(&mut app, 80, 24, t1 + Duration::from_secs(600));
    assert_eq!(
        app.shell_state
            .agent_status_clock
            .status_since(&ClientEndpointId::Local, "t1"),
        Some((AgentStatus::Blocked, None))
    );
    assert!(!screen_lines(&reconnected)[app.hit_map.agents[0].0.y as usize].contains("10m"));
}
