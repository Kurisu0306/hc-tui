//! End-to-end integration and `TestBackend` capture tests for Phase 1
//! opt-in helper folding (`fold_worker_helpers`) and collapsible `idle`
//! groups (`fold_idle_agents`).
use super::endpoint_nav::{app_multi, pending_attach};
use super::worker_fixture::{agent_row, opened, press};
use super::*;
use crate::chrome::snapshot::ClientEndpointId;
use crate::config::AgentPanelSortConfig::Spaces;
use crate::input::KeybindAction as A;
use crate::sidebar::fixture::{agent, machine};
use hc_proto::machine::MachineView;
use hc_proto::terminal::Terminal;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_prefs_file(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("hc-tui-p1-folds-{tag}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("prefs.json")
}

fn tabbed(address: &str, name: &str, space: &str, status: &str, created_ms: u64) -> Terminal {
    let mut term = agent(address, status);
    term.name = Some(name.into());
    term.created_ms = created_ms;
    term.labels.insert("herdr.space".into(), space.into());
    term.labels.insert("herdr.tab".into(), "tab".into());
    term
}

fn worker_with(address: &str, name: &str, parent: &str, status: &str, created_ms: u64) -> Terminal {
    let mut term = agent(address, status);
    term.name = Some(name.into());
    term.parent = Some(parent.into());
    term.created_ms = created_ms;
    term
}

fn build_fold_app(
    fold_helpers: bool,
    fold_idle: bool,
    prefs_file: PathBuf,
    terms: Vec<Terminal>,
    machines: Vec<MachineView>,
) -> App {
    let mut cfg = crate::config::Config::default();
    cfg.ui.agent_panel_sort = Spaces;
    cfg.ui.agent_panel_space_headers = true;
    cfg.ui.nest_worker_terminals = true;
    cfg.ui.fold_worker_helpers = fold_helpers;
    cfg.ui.fold_idle_agents = fold_idle;
    let live = cfg.live_keybinds();
    let mut shell = crate::chrome::ClientShellConfig::from_config(&cfg, None, None, PathBuf::new());
    shell.preferences = crate::preferences::load(&prefs_file).unwrap_or_default();
    shell.preferences_path = Some(prefs_file);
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
    app.area = (120, 40);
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

fn helper_fold_terms() -> Vec<Terminal> {
    vec![
        tabbed("t1", "lead", "shop", "working", 0),
        worker_with("t2", "helper-work", "t1", "working", 1),
        worker_with("t3", "helper-wait", "t1", "waiting", 2),
        worker_with("t4", "helper-blk", "t1", "blocked", 3),
        tabbed("t5", "solo", "other", "working", 4),
    ]
}

#[tokio::test]
async fn click_helper_summary_expands_parent_and_persists_across_reload() {
    let prefs_file = temp_prefs_file("summary-reload");
    let mut app = build_fold_app(true, false, prefs_file.clone(), helper_fold_terms(), vec![]);
    app.focused = Some("t5".into());
    app.refresh_projection();
    draw_to(&mut app, 120, 40);

    let (summary_rect, ep, parent_id) = app
        .hit_map
        .extra
        .agent_helper_summaries
        .first()
        .cloned()
        .expect("folded parent emits helper summary hit area");
    assert_eq!(ep, ClientEndpointId::Local);
    assert_eq!(parent_id, "t1");
    assert!(app.hit_map.agents.iter().any(|(_, id)| id == "t4"));
    assert!(!app.hit_map.agents.iter().any(|(_, id)| id == "t2"));

    press(&mut app, summary_rect);
    assert!(app.shell_state.expanded_agent_helpers.contains("t1"));
    assert_eq!(app.focused.as_deref(), Some("t5"));
    assert!(app.popup.is_none());

    let saved = crate::preferences::load(&prefs_file).expect("preferences persisted");
    assert_eq!(saved.expanded_agent_helpers, vec!["t1"]);

    let mut reloaded = build_fold_app(true, false, prefs_file.clone(), helper_fold_terms(), vec![]);
    assert!(reloaded.shell_state.expanded_agent_helpers.contains("t1"));
    draw_to(&mut reloaded, 120, 40);
    assert!(reloaded.hit_map.agents.iter().any(|(_, id)| id == "t2"));
    assert!(reloaded.hit_map.extra.agent_helper_summaries.is_empty());
    let _ = std::fs::remove_dir_all(prefs_file.parent().unwrap());
}

#[tokio::test]
async fn parent_chevron_toggles_without_activating_while_row_activates_and_all_blocked_toggles() {
    let prefs_file = temp_prefs_file("chevron-all-blocked");
    let mut app = build_fold_app(true, false, prefs_file.clone(), helper_fold_terms(), vec![]);
    app.toggle_expanded_agent_helpers(&ClientEndpointId::Local, "t1".into());
    app.focused = Some("t5".into());
    app.refresh_projection();
    draw_to(&mut app, 120, 40);

    let (toggle_rect, ep, pid) = app
        .hit_map
        .extra
        .agent_helper_toggles
        .iter()
        .find(|(_, _, id)| id == "t1")
        .cloned()
        .expect("expanded parent has chevron toggle");
    assert_eq!(ep, ClientEndpointId::Local);
    assert_eq!(pid, "t1");
    press(&mut app, toggle_rect);
    assert!(!app.shell_state.expanded_agent_helpers.contains("t1"));
    assert_eq!(app.focused.as_deref(), Some("t5"));

    let row_rect = agent_row(&app, "t1");
    press(&mut app, row_rect);
    assert_eq!(app.focused.as_deref(), Some("t1"));

    // Parent with ONLY a Blocked helper omits summary row while folded, yet exposes `▸` toggle.
    let all_blocked = vec![
        tabbed("t1", "lead", "shop", "working", 0),
        worker_with("t2", "helper-blk", "t1", "blocked", 1),
        tabbed("t5", "solo", "other", "working", 2),
    ];
    let blk_prefs = temp_prefs_file("blk-only");
    let mut blk_app = build_fold_app(true, false, blk_prefs.clone(), all_blocked, vec![]);
    blk_app.focused = Some("t5".into());
    blk_app.refresh_projection();
    draw_to(&mut blk_app, 120, 40);
    assert!(blk_app.hit_map.extra.agent_helper_summaries.is_empty());
    let (blk_toggle, _, _) = blk_app.hit_map.extra.agent_helper_toggles[0].clone();
    press(&mut blk_app, blk_toggle);
    assert!(blk_app.shell_state.expanded_agent_helpers.contains("t1"));
    assert_eq!(blk_app.focused.as_deref(), Some("t5"));
    let _ = std::fs::remove_dir_all(prefs_file.parent().unwrap());
    let _ = std::fs::remove_dir_all(blk_prefs.parent().unwrap());
}

#[tokio::test]
async fn idle_header_click_toggles_and_persists_across_reload() {
    let prefs_file = temp_prefs_file("idle-reload");
    let terms = vec![
        tabbed("t1", "lead", "shop", "working", 0),
        tabbed("t2", "sleeper-1", "shop", "idle", 1),
        tabbed("t3", "sleeper-2", "quiet", "idle", 2),
    ];
    let mut app = build_fold_app(false, true, prefs_file.clone(), terms.clone(), vec![]);
    app.focused = Some("t1".into());
    app.refresh_projection();
    draw_to(&mut app, 120, 40);

    let idle_rect = app
        .hit_map
        .extra
        .agent_idle_header
        .expect("idle group header drawn");
    assert!(
        !app.hit_map
            .agents
            .iter()
            .any(|(_, id)| id == "t2" || id == "t3")
    );

    press(&mut app, idle_rect);
    assert_eq!(app.shell_state.agent_idle_group_expanded, Some(true));
    assert_eq!(
        crate::preferences::load(&prefs_file).and_then(|p| p.agent_idle_group_expanded),
        Some(true)
    );
    draw_to(&mut app, 120, 40);
    assert!(app.hit_map.agents.iter().any(|(_, id)| id == "t2"));
    assert!(app.hit_map.agents.iter().any(|(_, id)| id == "t3"));

    let mut reloaded = build_fold_app(false, true, prefs_file.clone(), terms, vec![]);
    assert_eq!(reloaded.shell_state.agent_idle_group_expanded, Some(true));
    draw_to(&mut reloaded, 120, 40);
    let idle_rect = reloaded.hit_map.extra.agent_idle_header.unwrap();
    press(&mut reloaded, idle_rect);
    assert_eq!(reloaded.shell_state.agent_idle_group_expanded, Some(false));
    let _ = std::fs::remove_dir_all(prefs_file.parent().unwrap());
}

#[tokio::test]
async fn worker_popup_passes_through_helper_summary_toggle_and_idle_header_clicks() {
    let prefs_file = temp_prefs_file("popup-pass");
    let mut terms = helper_fold_terms();
    terms.push(tabbed("t6", "sleeper", "quiet", "idle", 5));
    let mut app = build_fold_app(true, true, prefs_file.clone(), terms, vec![]);
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.open_worker_popup("t4".into());
    draw_to(&mut app, 120, 40);
    assert!(opened(&app) == Some("t4"));

    let summary_rect = app.hit_map.extra.agent_helper_summaries[0].0;
    press(&mut app, summary_rect);
    assert!(app.popup.is_none());
    assert!(app.shell_state.expanded_agent_helpers.contains("t1"));

    app.open_worker_popup("t4".into());
    draw_to(&mut app, 120, 40);
    let toggle_rect = app.hit_map.extra.agent_helper_toggles[0].0;
    press(&mut app, toggle_rect);
    assert!(app.popup.is_none());
    assert!(!app.shell_state.expanded_agent_helpers.contains("t1"));

    app.open_worker_popup("t4".into());
    draw_to(&mut app, 120, 40);
    let idle_rect = app.hit_map.extra.agent_idle_header.unwrap();
    press(&mut app, idle_rect);
    assert!(app.popup.is_none());
    assert_eq!(app.shell_state.agent_idle_group_expanded, Some(true));
    let _ = std::fs::remove_dir_all(prefs_file.parent().unwrap());
}

#[tokio::test]
async fn keybind_actions_toggle_enclosing_parent_and_idle_group_when_enabled() {
    let mut terms = helper_fold_terms();
    terms.push(tabbed("t6", "sleeper", "quiet", "idle", 5));

    let prefs_off = temp_prefs_file("keys-off");
    let mut off = build_fold_app(false, false, prefs_off.clone(), terms.clone(), vec![]);
    off.focused = Some("t1".into());
    off.refresh_projection();
    off.on_action(A::ToggleWorkerHelpers, 120);
    off.on_action(A::ToggleIdleAgents, 120);
    assert!(off.shell_state.expanded_agent_helpers.is_empty());
    assert_eq!(off.shell_state.agent_idle_group_expanded, None);

    let prefs_on = temp_prefs_file("keys-on");
    let mut app = build_fold_app(true, true, prefs_on.clone(), terms, vec![]);
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.on_action(A::ToggleWorkerHelpers, 120);
    assert!(app.shell_state.expanded_agent_helpers.contains("t1"));
    app.on_action(A::ToggleWorkerHelpers, 120);
    assert!(!app.shell_state.expanded_agent_helpers.contains("t1"));

    // Focused peeking child (or worker popup open on child) resolves to enclosing parent `t1`.
    app.focused = Some("t4".into());
    app.refresh_projection();
    app.on_action(A::ToggleWorkerHelpers, 120);
    assert!(app.shell_state.expanded_agent_helpers.contains("t1"));
    app.on_action(A::ToggleWorkerHelpers, 120);
    assert!(!app.shell_state.expanded_agent_helpers.contains("t1"));

    app.focused = Some("t5".into());
    app.refresh_projection();
    app.on_action(A::ToggleWorkerHelpers, 120);
    assert!(app.shell_state.expanded_agent_helpers.is_empty());

    app.on_action(A::ToggleIdleAgents, 120);
    assert_eq!(app.shell_state.agent_idle_group_expanded, Some(true));
    app.on_action(A::ToggleIdleAgents, 120);
    assert_eq!(app.shell_state.agent_idle_group_expanded, Some(false));
    let _ = std::fs::remove_dir_all(prefs_off.parent().unwrap());
    let _ = std::fs::remove_dir_all(prefs_on.parent().unwrap());
}

#[tokio::test]
async fn multi_endpoint_isolation_pure_render_and_explicit_nav_reveal() {
    let mut app = app_multi(
        vec![
            tabbed("t1", "loc-lead", "shop", "working", 0),
            worker_with("t2", "loc-done", "t1", "done", 1),
            tabbed("host-a/t3", "rem-lead", "shop", "working", 0),
            worker_with("host-a/t4", "rem-done", "host-a/t3", "done", 1),
            worker_with("host-a/t5", "rem-blk", "host-a/t3", "blocked", 2),
            tabbed("t6", "loc-idle", "quiet", "idle", 3),
        ],
        vec![machine("host-a", "connected")],
    );
    pending_attach(&mut app);
    app.shell.agent_panel_sort = Spaces;
    app.shell.agent_panel_space_headers = true;
    app.shell.nest_worker_terminals = true;
    app.shell.fold_worker_helpers = true;
    app.shell.fold_idle_agents = true;
    app.focused = Some("t1".into());
    app.refresh_projection();
    draw_to(&mut app, 120, 40);

    let (rem_sum, ep, pid) = app
        .hit_map
        .extra
        .agent_helper_summaries
        .iter()
        .find(|(_, ep, _)| *ep == ClientEndpointId::Remote("host-a".into()))
        .cloned()
        .expect("host-a folded parent emits summary");
    assert_eq!(pid, "host-a/t3");
    press(&mut app, rem_sum);
    assert!(app.shell_state.expanded_agent_helpers.is_empty());
    assert!(app.shell_state.remote_expanded_agent_helpers[&ep].contains("host-a/t3"));

    // Pure render with folded idle focus does not mutate saved idle preference; explicit reveal does.
    app.focused = Some("t6".into());
    app.refresh_projection();
    draw_to(&mut app, 120, 40);
    assert_eq!(app.shell_state.agent_idle_group_expanded, None);

    app.shell_state.remote_expanded_agent_helpers.clear();
    app.unfold_agent_space_of(&ep, "host-a/t5");
    assert!(
        !app.shell_state
            .remote_expanded_agent_helpers
            .get(&ep)
            .is_some_and(|s| s.contains("host-a/t3"))
    );
    app.unfold_agent_space_of(&ep, "host-a/t4");
    assert!(app.shell_state.remote_expanded_agent_helpers[&ep].contains("host-a/t3"));
    app.unfold_agent_space_of(&ClientEndpointId::Local, "t6");
    assert_eq!(app.shell_state.agent_idle_group_expanded, Some(true));
}

#[path = "sidebar_helper_fold_captures.rs"]
mod captures;
