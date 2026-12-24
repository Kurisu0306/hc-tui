//! hc-tui only: `[ui] workspace_tab_rows` entries in short or widely spaced
//! sidebar bodies.
use super::endpoint_nav::pending_attach;
use super::sidebar_tab_rows::tab_rows_app;
use super::*;

#[tokio::test]
async fn a_huge_row_gap_does_not_overflow_the_single_machine_list() {
    let mut app = app_with_tabs(&[
        ("t1", "shop", "api"),
        ("t2", "shop", "web"),
        ("t3", "docs", "main"),
    ]);
    pending_attach(&mut app);
    app.shell.workspace_tab_rows = true;
    app.shell.spaces.row_gap = u16::MAX;
    app.focused = Some("t1".into());
    app.refresh_projection();
    draw_to(&mut app, 100, 32);
    let drawn = app
        .hit_map
        .workspaces
        .iter()
        .map(|hit| hit.workspace_id.clone())
        .collect::<Vec<_>>();
    assert_eq!(drawn, [super::agent_fixtures::workspace_of(&app, "shop")]);
}

fn drawn(app: &App, workspace: &str) -> bool {
    let id = super::agent_fixtures::workspace_of(app, workspace);
    app.hit_map
        .workspaces
        .iter()
        .any(|hit| hit.workspace_id == id)
}

#[tokio::test]
async fn a_focused_workspace_with_many_child_rows_fits_below_its_machine_heading() {
    // At these heights the sidebar body is 2 to 5 rows: `Local` plus shop's
    // own row fit, but not with all four of shop's child rows.
    let mut app = tab_rows_app(true);
    for rows in 9..=16 {
        let backend = draw_to(&mut app, 100, rows);
        let lines = screen_lines(&backend);
        assert!(drawn(&app, "shop"), "{rows} rows: {lines:#?}");
        assert!(
            lines.iter().any(|line| line.contains("▾ Local")),
            "{rows} rows: {lines:#?}"
        );
    }
}

/// One wheel step over the machines list body.
fn wheel(app: &mut App, kind: input::MouseEventKind) {
    let body = app.hit_map.workspace_body;
    app.on_input(
        input::UiEvent::Mouse(input::MouseInput {
            kind,
            col: body.x + 1,
            row: body.y,
            mods: hc_vt::Mods::NONE,
            sgr_position: None,
        }),
        120,
    );
}

/// At 17 rows the body shows `Local` and `shop` with its tab rows, not
/// `docs`. `switch` moves focus to `docs`; the list scrolls to it, and the
/// wheel still moves the list afterwards.
fn switching_reveals_the_target_and_keeps_the_wheel(switch: impl FnOnce(&mut App)) {
    const ROWS: u16 = 17;
    let mut app = tab_rows_app(true);
    draw_to(&mut app, 100, ROWS);
    assert!(drawn(&app, "shop") && !drawn(&app, "docs"));
    switch(&mut app);
    assert_eq!(app.focused.as_deref(), Some("t4"));
    draw_to(&mut app, 100, ROWS);
    assert!(drawn(&app, "docs"), "the switch reveals docs");
    let revealed = app.shell_state.workspace_scroll;
    assert!(revealed > 0);
    wheel(&mut app, input::MouseEventKind::ScrollUp);
    draw_to(&mut app, 100, ROWS);
    draw_to(&mut app, 100, ROWS);
    assert!(
        app.shell_state.workspace_scroll < revealed,
        "the wheel moves"
    );
    assert!(!drawn(&app, "docs"));
}

#[tokio::test]
async fn switch_workspace_reveals_its_target_on_the_machines_tree() {
    switching_reveals_the_target_and_keeps_the_wheel(|app| {
        app.on_action(crate::input::KeybindAction::SwitchWorkspace(1), 120);
    });
}

#[tokio::test]
async fn a_navigate_digit_reveals_its_target_on_the_machines_tree() {
    switching_reveals_the_target_and_keeps_the_wheel(|app| {
        app.mode = Mode::Navigate;
        app.on_navigate(input::Navigate::Select(1));
        assert_eq!(app.mode, Mode::Normal);
    });
}
