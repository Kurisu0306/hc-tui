//! The sidebar footer's `menu` launcher: a click opens the global command
//! menu above the footer, pointer and keys pick a row, and every row runs
//! the action its keybind runs.
use super::*;
use crate::app::input::{MouseButton, MouseEventKind};
use hc_vt::{Action, Key, Mods};

fn click(app: &mut App, col: u16, row: u16) {
    app.on_input(
        input::UiEvent::Mouse(input::MouseInput {
            kind: MouseEventKind::Down(MouseButton::Left),
            col,
            row,
            mods: Mods::NONE,
            sgr_position: None,
        }),
        120,
    );
}

fn press(app: &mut App, key: Key) {
    app.on_input(
        input::UiEvent::Key(term_key(key, Mods::NONE, Action::Press)),
        120,
    );
}

/// Draws once, presses the footer launcher and draws the open menu, so
/// the row hits exist for the follow-up gesture.
fn open_menu(app: &mut App) {
    app.area = (80, 24);
    draw_to(app, 80, 24);
    let launcher = app.hit_map.global_launcher;
    assert!(!launcher.is_empty(), "the footer launcher has a hit");
    click(app, launcher.x, launcher.y);
    assert!(app.global_menu.is_some(), "the launcher opens the menu");
    draw_to(app, 80, 24);
}

fn labels(app: &App) -> Vec<&'static str> {
    app.global_menu_items()
        .iter()
        .map(|item| item.label)
        .collect()
}

#[tokio::test]
async fn the_launcher_opens_the_menu_above_the_footer() {
    let mut app = app_with(&["t1"]);
    app.shell.pinned_agents = true;
    app.area = (80, 24);
    draw_to(&mut app, 80, 24);
    let launcher = app.hit_map.global_launcher;
    click(&mut app, launcher.x, launcher.y);
    let backend = draw_to(&mut app, 80, 24);
    let screen = screen_lines(&backend).join("\n");
    for label in [
        "settings",
        "keybinds",
        "reload config",
        "pin agent",
        "toggle pinned agents",
        "detach",
    ] {
        assert!(screen.contains(label), "{label} is drawn: {screen}");
    }
    assert!(
        app.hit_map
            .global_menu_rows
            .iter()
            .all(|(row, _)| row.y < launcher.y),
        "the menu sits above the footer launcher"
    );
    assert_eq!(app.hit_map.global_menu_rows.len(), 6);
}

#[tokio::test]
async fn a_second_press_on_the_launcher_closes_it() {
    let mut app = app_with(&["t1"]);
    open_menu(&mut app);
    let launcher = app.hit_map.global_launcher;
    click(&mut app, launcher.x, launcher.y);
    assert!(app.global_menu.is_none(), "the launcher toggles the menu");
}

#[tokio::test]
async fn clicking_a_row_runs_its_action() {
    let mut app = app_with(&["t1"]);
    open_menu(&mut app);
    let row = app.hit_map.global_menu_rows[0].0;
    click(&mut app, row.x, row.y);
    assert!(app.global_menu.is_none(), "the menu closes on activation");
    assert!(app.settings.is_some(), "settings opens");
}

#[tokio::test]
async fn the_keyboard_moves_and_activates() {
    let mut app = app_with(&["t1"]);
    open_menu(&mut app);
    press(&mut app, Key::ArrowDown);
    assert_eq!(app.global_menu.as_ref().unwrap().highlighted, 1);
    press(&mut app, Key::Enter);
    assert!(app.global_menu.is_none());
    assert!(app.help, "the keybinds row opens the help overlay");
}

#[tokio::test]
async fn escape_closes_the_menu() {
    let mut app = app_with(&["t1"]);
    open_menu(&mut app);
    press(&mut app, Key::Escape);
    assert!(app.global_menu.is_none());
}

#[tokio::test]
async fn a_press_outside_closes_the_menu() {
    let mut app = app_with(&["t1"]);
    open_menu(&mut app);
    click(&mut app, 78, 22);
    assert!(app.global_menu.is_none());
}

#[tokio::test]
async fn a_known_update_adds_the_update_row() {
    let mut app = app_with(&["t1"]);
    app.shell.pinned_agents = true;
    app.update_latest = Some("9.9.9".into());
    assert_eq!(
        labels(&app),
        vec![
            "settings",
            "keybinds",
            "reload config",
            "update ready",
            "pin agent",
            "toggle pinned agents",
            "detach"
        ]
    );
    open_menu(&mut app);
    let row = app.hit_map.global_menu_rows[3].0;
    click(&mut app, row.x, row.y);
    assert!(app.update_modal.is_some(), "the update card opens");
}

#[tokio::test]
async fn no_update_row_without_a_release_note() {
    let mut app = app_with(&["t1"]);
    assert_eq!(
        labels(&app),
        vec!["settings", "keybinds", "reload config", "detach"],
        "the pin rows come with `pinned_agents`"
    );
    app.shell.pinned_agents = true;
    assert_eq!(
        labels(&app),
        vec![
            "settings",
            "keybinds",
            "reload config",
            "pin agent",
            "toggle pinned agents",
            "detach"
        ]
    );
}
