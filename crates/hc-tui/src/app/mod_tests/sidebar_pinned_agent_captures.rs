//! Offline `TestBackend` screen captures `(a)`–`(d)` for Phase 2 opt-in
//! `pinned_agents` across baseline, expanded, collapsed, and multi-endpoint panels.
use super::*;
use crate::preferences::ClientChromePreferences;

fn capture_cols(app: &mut App, cols: usize) -> Vec<String> {
    let backend = draw_to(app, 100, 40);
    screen_lines(&backend)
        .into_iter()
        .map(|line| {
            line.chars()
                .take(cols)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .filter(|line| !line.is_empty())
        .collect()
}

fn capture_sidebar_lines(app: &mut App) -> Vec<String> {
    capture_cols(app, 28)
}

#[tokio::test]
async fn capture_pinned_agents_rendering_modes() {
    use crate::chrome::agent_rows::{PanelRow, panel_rows_with_folds};

    let terms = vec![
        tabbed("t1", "lead", "shop", "working", 0),
        worker_with("t2", "helper-done", "t1", "done", 1),
        worker_with("t3", "helper-wait", "t1", "waiting", 2),
        worker_with("t4", "helper-blk", "t1", "blocked", 3),
        tabbed("t5", "active-api", "api", "working", 4),
        tabbed("t6", "sleeper", "quiet", "idle", 5),
        tabbed("t7", "pinned-idle", "shop", "idle", 6),
    ];

    // (a) Baseline: `pinned_agents = false` with pre-populated saved pins -> identical legacy output.
    let dir_a = TestDir::new("hc-tui-p2-cap-a");
    let prefs_a = dir_a.join("prefs.json");
    crate::preferences::store(
        &prefs_a,
        &ClientChromePreferences {
            pinned_agents: vec!["t1".into(), "t7".into()],
            ..ClientChromePreferences::default()
        },
    )
    .unwrap();
    let mut a_app = build_pin_app(false, true, true, prefs_a, terms.clone(), vec![]);
    a_app.focused = Some("t1".into());
    a_app.refresh_projection();
    let lines_a = capture_sidebar_lines(&mut a_app);
    println!(
        "=== CAPTURE (a) pinned_agents=false ===\n{}\n",
        lines_a.join("\n")
    );
    let joined_a = lines_a.join("\n");
    assert!(!joined_a.contains("pinned"));

    // (b) Pinned expanded + fold_worker_helpers + fold_idle_agents.
    let dir_b = TestDir::new("hc-tui-p2-cap-b");
    let prefs_b = dir_b.join("prefs.json");
    let mut b_app = build_pin_app(true, true, true, prefs_b, terms.clone(), vec![]);
    b_app.shell_state.pinned_agents.insert("t1".into());
    b_app.shell_state.pinned_agents.insert("t7".into());
    b_app.focused = Some("t1".into());
    b_app.refresh_projection();
    let lines_b = capture_sidebar_lines(&mut b_app);
    println!(
        "=== CAPTURE (b) pinned expanded ===\n{}\n",
        lines_b.join("\n")
    );
    let joined_b = lines_b.join("\n");
    assert!(has_header(&joined_b, "pinned", "▾"));
    assert!(joined_b.contains("pinned-idle"));
    assert!(joined_b.contains("helper-blk"));
    assert!(joined_b.contains("+2 helpers"));
    assert!(has_header(&joined_b, "idle", "1 ▸"));

    // (c) Pinned collapsed (`▸ pinned 5`) holding focused agent (`contains_focused == true`).
    let header_rect = b_app.hit_map.extra.agent_pinned_header.unwrap();
    press(&mut b_app, header_rect);
    let lines_c = capture_sidebar_lines(&mut b_app);
    println!(
        "=== CAPTURE (c) pinned collapsed (holding focused) ===\n{}\n",
        lines_c.join("\n")
    );
    let joined_c = lines_c.join("\n");
    assert!(has_header(&joined_c, "pinned", "5 ▸"));
    assert!(joined_c.contains("active-api"));
    assert!(has_header(&joined_c, "idle", "1 ▸"));
    assert_eq!(b_app.shell_state.agent_pinned_group_expanded, Some(false));
    let folds_c = b_app.agent_folds();
    let rows_c = panel_rows_with_folds(&b_app.projection.snapshot, &b_app.shell, &folds_c);
    assert!(matches!(
        rows_c.first(),
        Some(row @ PanelRow::PinnedHeader { contains_focused: true, .. }) if row.encloses_focused()
    ));

    // (d) Agent right-click context menu displaying `Pin agent` (plus global command menu check).
    let t5_rect = b_app
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "t5")
        .unwrap()
        .0;
    right_click(&mut b_app, t5_rect);
    let lines_d = capture_cols(&mut b_app, 52);
    println!(
        "=== CAPTURE (d) agent right-click context menu (Pin agent) ===\n{}\n",
        lines_d.join("\n")
    );
    let joined_d = lines_d.join("\n");
    assert!(joined_d.contains("Pin agent"));
    b_app.menu = None;
    let launcher_rect = b_app.hit_map.global_launcher;
    press(&mut b_app, launcher_rect);
    let lines_d2 = capture_cols(&mut b_app, 42);
    println!(
        "=== CAPTURE (d2) global command menu ===\n{}\n",
        lines_d2.join("\n")
    );
    let joined_d2 = lines_d2.join("\n");
    assert!(joined_d2.contains("unpin agent"));
    assert!(joined_d2.contains("toggle pinned agents"));

    // (e) Multi-endpoint expanded panel with pinned agents on local and `host-a`.
    let dir_e = TestDir::new("hc-tui-p2-cap-e");
    let prefs_e = dir_e.join("prefs.json");
    let mut e_app = app_multi(
        vec![
            tabbed("t1", "loc-lead", "shop", "working", 0),
            tabbed("t2", "loc-other", "api", "waiting", 1),
            tabbed("host-a/r1", "rem-lead", "shop", "working", 0),
            tabbed("host-a/r2", "rem-other", "web", "working", 1),
        ],
        vec![machine("host-a", "connected")],
    );
    pending_attach(&mut e_app);
    e_app.shell.agent_panel_sort = Spaces;
    e_app.shell.agent_panel_space_headers = true;
    e_app.shell.nest_worker_terminals = true;
    e_app.shell.pinned_agents = true;
    e_app.shell.preferences_path = Some(prefs_e);
    e_app.shell_state.pinned_agents.insert("t1".into());
    e_app
        .shell_state
        .remote_pinned_agents
        .entry(ClientEndpointId::Remote("host-a".into()))
        .or_default()
        .insert("host-a/r1".into());
    e_app.focused = Some("t1".into());
    e_app.refresh_projection();
    let lines_e = capture_sidebar_lines(&mut e_app);
    println!(
        "=== CAPTURE (e) multi-endpoint pinned ===\n{}\n",
        lines_e.join("\n")
    );
    let joined_e = lines_e.join("\n");
    assert!(has_header(&joined_e, "pinned", "▾"));
    assert!(joined_e.contains("loc-lead"));
    assert!(joined_e.contains("rem-lead"));
    assert!(joined_e.contains("loc-other"));
    assert!(joined_e.contains("rem-other"));
}
