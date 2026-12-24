//! hc-tui only: the sidebar's machine badge names a remote machine's own
//! state: down, or waiting for a login.
use super::endpoint_nav::{app_multi, pending_attach, spaced_term};
use super::*;
use crate::sidebar::fixture::machine;
use hc_proto::watch::Link;

fn app_with_host_a(state: &str) -> App {
    let mut app = app_multi(
        vec![spaced_term("t1", "one")],
        vec![machine("host-a", state)],
    );
    pending_attach(&mut app);
    app.sidebar_width = 26;
    app
}

/// The sidebar row naming `label`, and its screen row.
fn machine_row(backend: &TestBackend, label: &str) -> (u16, String) {
    let lines = screen_lines(backend);
    lines
        .iter()
        .enumerate()
        .map(|(y, line)| (y as u16, line.chars().take(26).collect::<String>()))
        .find(|(_, line)| line.contains(&format!("▾ {label}")))
        .unwrap_or_else(|| panic!("no {label} row:\n{}", lines.join("\n")))
}

/// The foreground of the first cell of `text` on row `y`.
fn colour_of(backend: &TestBackend, y: u16, text: &str) -> ratatui::style::Color {
    let line = &screen_lines(backend)[y as usize];
    let byte = line.find(text).expect("text on row");
    let x = line[..byte].chars().count() as u16;
    backend.buffer()[(x, y)].fg
}

#[tokio::test]
async fn an_unreachable_machine_names_its_state_in_grey() {
    let mut app = app_with_host_a("unreachable");
    let grey = app.shell.palette.overlay0;
    let backend = draw_to(&mut app, 100, 24);
    let (y, line) = machine_row(&backend, "host-a");
    assert!(line.contains("· unreachable"), "{line}");
    assert!(!line.contains("! error"), "{line}");
    assert_eq!(colour_of(&backend, y, "· unreachable"), grey);
}

#[tokio::test]
async fn a_state_word_from_a_newer_core_is_shown_as_is() {
    let mut app = app_with_host_a("on_hold");
    let backend = draw_to(&mut app, 100, 24);
    let (_, line) = machine_row(&backend, "host-a");
    assert!(line.contains("· on hold"), "{line}");
}

#[tokio::test]
async fn a_sidebar_too_narrow_for_the_state_word_shows_an_error() {
    let mut app = app_with_host_a("waiting_for_the_network");
    let red = app.shell.palette.red;
    let backend = draw_to(&mut app, 100, 24);
    let (y, line) = machine_row(&backend, "host-a");
    assert!(line.contains("! error"), "{line}");
    assert!(!line.contains("waiting"), "{line}");
    assert_eq!(colour_of(&backend, y, "! error"), red);
}

#[tokio::test]
async fn a_machine_needing_a_login_says_so_in_red() {
    let mut app = app_with_host_a("needs_login");
    let red = app.shell.palette.red;
    let backend = draw_to(&mut app, 100, 24);
    let (y, line) = machine_row(&backend, "host-a");
    assert!(line.contains("! needs login"), "{line}");
    assert!(!line.contains("! error"), "{line}");
    assert_eq!(colour_of(&backend, y, "! needs login"), red);
}

#[tokio::test]
async fn a_sidebar_too_narrow_for_the_login_words_shows_an_error() {
    let mut app = app_with_host_a("needs_login");
    app.sidebar_width = 18;
    let backend = draw_to(&mut app, 100, 24);
    let screen = screen_lines(&backend).join("\n");
    assert!(screen.contains("! error"), "{screen}");
    assert!(!screen.contains("needs"), "{screen}");
}

#[tokio::test]
async fn a_lost_machine_list_stays_an_error_whatever_the_last_state_was() {
    let mut app = app_with_host_a("unreachable");
    app.view.rpc = Link::Offline {
        attempt: 2,
        error: "closed".into(),
    };
    app.refresh_projection();
    let backend = draw_to(&mut app, 100, 24);
    let (_, line) = machine_row(&backend, "host-a");
    assert!(line.contains("! error"), "{line}");
}
