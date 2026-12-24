//! The machine placeholder: an active remote machine with no snapshot
//! draws grey `<label>: <state word>. Select a connected machine.` in the
//! pane area instead of a blank pane (herdr `composition.rs`
//! `compose_unavailable`).
use super::endpoint_nav::{app_multi, pending_attach, spaced_term};
use super::*;
use crate::sidebar::fixture::machine;

/// Local `t1` and `host-a` listed in `state` with no terminals, focus
/// still on its vanished `host-a/t3` (focus only moves off a vanished
/// terminal in Normal mode).
fn snapshotless_app(state: &str) -> App {
    let mut app = app_multi(
        vec![spaced_term("t1", "one")],
        vec![machine("host-a", state)],
    );
    pending_attach(&mut app);
    app.focused = Some("host-a/t3".into());
    app.refresh_projection();
    app
}

fn row(backend: &TestBackend, y: u16) -> String {
    screen_lines(backend)[y as usize].clone()
}

/// The pane area's first row with the placeholder, and its start column.
fn find_placeholder(backend: &TestBackend, text: &str) -> (u16, u16) {
    for (y, line) in screen_lines(backend).iter().enumerate() {
        if let Some(byte) = line.find(text) {
            return (line[..byte].chars().count() as u16, y as u16);
        }
    }
    panic!("{text:?} missing:\n{}", screen_lines(backend).join("\n"));
}

fn assert_grey(backend: &TestBackend, text: &str, grey: ratatui::style::Color) {
    let (x, y) = find_placeholder(backend, text);
    for dx in 0..text.chars().count() as u16 {
        let cell = &backend.buffer()[(x + dx, y)];
        if cell.symbol() != " " {
            assert_eq!(cell.fg, grey, "{:?} is not grey", cell.symbol());
        }
    }
}

#[tokio::test]
async fn a_reconnecting_machine_without_a_snapshot_shows_the_placeholder() {
    let mut app = snapshotless_app("connected");
    app.view.inventory_mut().set_offline(true);
    app.refresh_projection();
    let grey = app.shell.palette.overlay0;
    let backend = draw_to(&mut app, 100, 24);
    assert_grey(
        &backend,
        "host-a: reconnecting. Select a connected machine.",
        grey,
    );
}

#[tokio::test]
async fn a_connecting_machine_without_a_snapshot_shows_the_placeholder() {
    let mut app = snapshotless_app("connecting");
    let grey = app.shell.palette.overlay0;
    let backend = draw_to(&mut app, 100, 24);
    assert_grey(
        &backend,
        "host-a: connecting. Select a connected machine.",
        grey,
    );
}

#[tokio::test]
async fn an_attention_machine_without_a_snapshot_shows_the_placeholder() {
    let mut app = snapshotless_app("failed");
    let grey = app.shell.palette.overlay0;
    let backend = draw_to(&mut app, 100, 24);
    assert_grey(
        &backend,
        "host-a: attention. Select a connected machine.",
        grey,
    );
}

#[tokio::test]
async fn the_mobile_layout_puts_the_placeholder_on_the_first_pane_row() {
    let mut app = snapshotless_app("connecting");
    app.area = (40, 24);
    let grey = app.shell.palette.overlay0;
    let backend = draw_to(&mut app, 40, 24);
    let text = "host-a: connecting. Select a connected machine.";
    // 40 columns clips the text; no banner shows with the placeholder.
    let shown = "host-a: connecting. Select a conn";
    assert_grey(&backend, shown, grey);
    let (x, y) = find_placeholder(&backend, shown);
    assert_eq!(x, 0);
    assert_eq!(y, 2, "placeholder sits on the row under the mobile header");
    assert!(!row(&backend, y).contains(text));
}

#[tokio::test]
async fn a_narrow_placeholder_truncates_at_the_pane_edge() {
    let mut app = snapshotless_app("connecting");
    // 14 columns is the mobile layout: the text is clipped to the frame.
    let backend = draw_to(&mut app, 14, 24);
    let (x, y) = find_placeholder(&backend, "host-a: connec");
    assert_eq!(x, 0);
    assert_eq!(y, 2);
    let line = row(&backend, y);
    assert!(!line.contains("connected machine."), "{line:?}");
    assert!(line.chars().count() <= 14, "{line:?}");
}

#[tokio::test]
async fn a_machine_with_a_snapshot_shows_no_placeholder() {
    let mut app = app_multi(
        vec![spaced_term("t1", "one"), spaced_term("host-a/t3", "three")],
        vec![machine("host-a", "connecting")],
    );
    pending_attach(&mut app);
    app.focused = Some("host-a/t3".into());
    app.refresh_projection();
    let backend = draw_to(&mut app, 100, 24);
    let screen = screen_lines(&backend).join("\n");
    assert!(!screen.contains("Select a connected machine."), "{screen}");
}

#[tokio::test]
async fn an_online_machine_without_a_snapshot_shows_no_placeholder() {
    let mut app = snapshotless_app("connected");
    let backend = draw_to(&mut app, 100, 24);
    let screen = screen_lines(&backend).join("\n");
    assert!(!screen.contains("Select a connected machine."), "{screen}");
}

#[tokio::test]
async fn the_local_machine_shows_no_placeholder() {
    let mut app = snapshotless_app("connecting");
    app.focused = Some("t1".into());
    app.refresh_projection();
    let backend = draw_to(&mut app, 100, 24);
    let screen = screen_lines(&backend).join("\n");
    assert!(!screen.contains("Select a connected machine."), "{screen}");
}

/// No banner (`<glyph> host-a · <state word>`) anywhere on screen; the
/// sidebar badge reads `host-a    ◐ connecting`, so only the banner shape is
/// checked.
fn assert_no_banner(backend: &TestBackend) {
    let screen = screen_lines(backend).join("\n");
    assert!(!screen.contains("host-a ·"), "{screen}");
}

#[tokio::test]
async fn the_placeholder_draws_without_a_banner() {
    let mut app = snapshotless_app("connecting");
    let backend = draw_to(&mut app, 100, 24);
    find_placeholder(&backend, "host-a: connecting. Select a connected machine.");
    assert_no_banner(&backend);
}

#[tokio::test]
async fn the_placeholder_stays_intact_under_a_config_diagnostic() {
    let mut app = snapshotless_app("connecting");
    app.shell.startup_config_diagnostic = Some("config problem".into());
    let backend = draw_to(&mut app, 80, 24);
    find_placeholder(&backend, "host-a: connecting. Select a connected machine.");
    assert_no_banner(&backend);
}

#[tokio::test]
async fn the_placeholder_stays_intact_with_the_tab_bar_at_the_bottom() {
    let mut app = snapshotless_app("connecting");
    app.shell.tab_bar_position = crate::config::TabBarPositionConfig::Bottom;
    let backend = draw_to(&mut app, 100, 24);
    find_placeholder(&backend, "host-a: connecting. Select a connected machine.");
    assert_no_banner(&backend);
}

#[tokio::test]
async fn the_mobile_placeholder_stays_intact_under_a_config_diagnostic() {
    let mut app = snapshotless_app("connecting");
    app.area = (40, 24);
    app.shell.startup_config_diagnostic = Some("config problem".into());
    let backend = draw_to(&mut app, 40, 24);
    // The diagnostic card owns the top right of the pane, as in herdr, and
    // clips the 47-character text; what shows left of it is intact and
    // stays off the mobile header.
    let (x, y) = find_placeholder(&backend, "host-a: connecting.");
    assert_eq!((x, y), (0, 2));
    assert_no_banner(&backend);
}
