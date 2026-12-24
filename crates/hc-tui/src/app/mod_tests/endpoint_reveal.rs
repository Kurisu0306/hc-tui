//! Multi-endpoint sidebar scroll reveal and persisted machine-section
//! collapse tests.
use super::endpoint_nav::{app_multi, remote, spaced_term};
use super::*;
use crate::app::input::{MouseButton, MouseEventKind, MouseInput};
use crate::input::KeybindAction as A;
use crate::sidebar::fixture::machine;
use crate::test_support::TestDir;
use hc_vt::Mods;

fn click(app: &mut App, rect: ratatui::layout::Rect, width: u16) {
    let mouse = MouseInput {
        kind: MouseEventKind::Down(MouseButton::Left),
        col: rect.x,
        row: rect.y,
        mods: Mods::NONE,
        sgr_position: None,
    };
    app.on_input(input::UiEvent::Mouse(mouse), width);
}

fn many_workspaces_app() -> App {
    let mut terms = Vec::new();
    for i in 1..=8 {
        terms.push(spaced_term(&format!("t{i}"), &format!("loc-{i}")));
    }
    for i in 1..=3 {
        terms.push(spaced_term(&format!("host-a/t{i}"), &format!("rem-{i}")));
    }
    // `host-z` is connected with zero workspaces so it sits after the last
    // workspace row in the machines sidebar.
    app_multi(
        terms,
        vec![
            machine("host-a", "connected"),
            machine("host-z", "connected"),
        ],
    )
}

#[tokio::test]
async fn revealing_the_first_local_workspace_shows_the_local_header() {
    let mut app = many_workspaces_app();
    app.area = (100, 22);
    // Start scrolled partway down the list, then reveal the first Local workspace.
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.shell_state.workspace_scroll = 5;
    app.shell_state.reveal_focused_workspace = true;

    let screen = screen_lines(&draw_to(&mut app, 100, 22)).join("\n");
    assert_eq!(app.shell_state.workspace_scroll, 0);
    assert!(
        screen.contains("▾ Local"),
        "Local header must be visible:\n{screen}"
    );
    assert!(
        screen.contains("loc-1"),
        "first workspace must be visible:\n{screen}"
    );
}

#[tokio::test]
async fn revealing_the_last_workspace_shows_a_trailing_empty_machine() {
    let mut app = many_workspaces_app();
    app.area = (100, 22);
    // Focus the very last workspace (`rem-3` on `host-a`), directly above
    // the empty connected machine `host-z`.
    app.focused = Some("host-a/t3".into());
    app.refresh_projection();
    app.shell_state.workspace_scroll = 0;
    app.shell_state.reveal_focused_workspace = true;

    let screen = screen_lines(&draw_to(&mut app, 100, 22)).join("\n");
    assert!(
        screen.contains("rem-3"),
        "last workspace must be visible:\n{screen}"
    );
    assert!(
        screen.contains("▾ host-z"),
        "trailing empty machine must be visible:\n{screen}"
    );
}

#[tokio::test]
async fn revealing_on_a_tiny_viewport_keeps_the_focused_workspace_visible() {
    let mut app = many_workspaces_app();
    // Tiny height where only 2 rows fit in the machines body (header + 2-row
    // workspace exceed it): the workspace itself must still be revealed.
    app.area = (100, 8);
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.shell_state.workspace_scroll = 4;
    app.shell_state.reveal_focused_workspace = true;

    let screen = screen_lines(&draw_to(&mut app, 100, 8)).join("\n");
    assert!(
        screen.contains("loc-1"),
        "focused workspace must remain visible:\n{screen}"
    );
}

#[tokio::test]
async fn machine_section_collapses_persist_and_reload_across_restarts() {
    let dir = TestDir::new("hctui-collapsed-endpoints");
    let prefs_path = dir.join("prefs.json");

    let mut app = app_multi(
        vec![spaced_term("t1", "one"), spaced_term("host-a/t2", "two")],
        vec![machine("host-a", "connected")],
    );
    app.shell.preferences_path = Some(prefs_path.clone());
    app.focused = Some("t1".into());
    app.refresh_projection();
    draw_to(&mut app, 100, 24);

    let local_hit = app
        .hit_map
        .machines
        .iter()
        .find(|hit| hit.endpoint_id == ClientEndpointId::Local)
        .expect("Local row")
        .collapse_toggle;
    click(&mut app, local_hit, 100);
    draw_to(&mut app, 100, 24);

    let remote_hit = app
        .hit_map
        .machines
        .iter()
        .find(|hit| hit.endpoint_id == remote("host-a"))
        .expect("host-a row")
        .collapse_toggle;
    click(&mut app, remote_hit, 100);

    let saved = crate::preferences::load(&prefs_path).expect("preferences written");
    assert!(saved.local_endpoint_collapsed);
    assert_eq!(saved.collapsed_endpoints, ["host-a"]);

    // A fresh App initialized from the same preferences file starts with both
    // machines collapsed.
    let (accepted, _rx) = mpsc::channel(1);
    let (rpc, sub) = crate::testcore::openers(accepted);
    let watcher = Watcher::with_openers(
        rpc,
        sub,
        hc_proto::watch::WatchParams {
            traversal: Some(crate::project::agent_traversal),
            ..hc_proto::watch::WatchParams::default()
        },
    );
    let open: OpenAttach = Arc::new(|_| unreachable!("no attach in this test"));
    let config = crate::config::Config::default();
    let live = config.live_keybinds();
    let mut shell = ClientShellConfig::from_config(&config, None, None, std::path::PathBuf::new());
    shell.preferences_path = Some(prefs_path.clone());
    shell.preferences = saved;
    let reloaded = App::new(watcher, open, live, shell, Arc::new(Probe::default()));
    assert!(
        reloaded
            .shell_state
            .collapsed_endpoints
            .contains(&ClientEndpointId::Local)
    );
    assert!(
        reloaded
            .shell_state
            .collapsed_endpoints
            .contains(&remote("host-a"))
    );

    // Navigating into a collapsed machine expands it and persists the change.
    app.on_action(A::NextWorkspace, 100);
    let updated = crate::preferences::load(&prefs_path).expect("preferences updated");
    assert!(
        updated.collapsed_endpoints.is_empty(),
        "auto-expanding host-a clears it from saved collapsed_endpoints"
    );
}
