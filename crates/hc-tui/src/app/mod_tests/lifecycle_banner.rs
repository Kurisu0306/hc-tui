//! The lifecycle banner: while the active remote machine is not Online,
//! `<glyph> <label> · <state word>` sits at the top right on surface0 in
//! the state colour (herdr `endpoint_notices.rs::render_lifecycle_banner`).
use super::endpoint_nav::{app_multi, pending_attach, spaced_term};
use super::*;
use crate::chrome::snapshot::ClientEndpointStatus;
use crate::sidebar::fixture::machine;

/// Local `t1` plus remote `host-a/t3` focused, `host-a` in `state`.
fn remote_app(state: &str) -> App {
    let mut app = app_multi(
        vec![spaced_term("t1", "one"), spaced_term("host-a/t3", "three")],
        vec![machine("host-a", state)],
    );
    pending_attach(&mut app);
    app.focused = Some("host-a/t3".into());
    app.refresh_projection();
    app.sync_target();
    app
}

/// The same app with the terminal stream down: every remote reports
/// `Reconnecting`.
fn reconnecting_app() -> App {
    let mut app = remote_app("connected");
    app.view.inventory_mut().set_offline(true);
    app.refresh_projection();
    app
}

fn row(backend: &TestBackend, y: u16) -> String {
    screen_lines(backend)[y as usize].clone()
}

fn whole(backend: &TestBackend) -> String {
    screen_lines(backend).join("\n")
}

fn assert_banner(app: &mut App, width: u16, text: &str, row_y: u16, color: ratatui::style::Color) {
    let backend = draw_to(app, width, 24);
    let line = row(&backend, row_y);
    let x = line
        .find(text)
        .unwrap_or_else(|| panic!("banner {text:?} missing from row {row_y}: {line:?}"));
    let x = line[..x].chars().count() as u16;
    let buf = backend.buffer();
    let len = text.chars().count() as u16;
    // Right aligned with one padding cell each side, on surface0.
    assert_eq!(
        x + len + 1,
        width,
        "banner is not flush top right: {line:?}"
    );
    assert_eq!(buf[(x - 1, row_y)].bg, app.shell.palette.surface0);
    assert_eq!(buf[(width - 1, row_y)].bg, app.shell.palette.surface0);
    for dx in 0..len {
        let cell = &buf[(x + dx, row_y)];
        if cell.symbol() != " " {
            assert_eq!(
                cell.fg,
                color,
                "{:?} not in the state colour",
                cell.symbol()
            );
        }
        assert_eq!(cell.bg, app.shell.palette.surface0);
    }
}

#[tokio::test]
async fn a_reconnecting_active_machine_renders_the_banner_top_right() {
    let mut app = reconnecting_app();
    assert_eq!(
        app.projection.endpoints[1].status,
        ClientEndpointStatus::Reconnecting
    );
    let yellow = app.shell.palette.yellow;
    assert_banner(&mut app, 100, "◐ host-a · reconnecting", 0, yellow);
}

#[tokio::test]
async fn a_connecting_active_machine_renders_the_banner() {
    let mut app = remote_app("connecting");
    let yellow = app.shell.palette.yellow;
    assert_banner(&mut app, 100, "◐ host-a · connecting", 0, yellow);
}

#[tokio::test]
async fn an_attention_active_machine_renders_the_banner_in_red() {
    let mut app = remote_app("failed");
    let red = app.shell.palette.red;
    assert_banner(&mut app, 100, "! host-a · attention", 0, red);
}

#[tokio::test]
async fn the_mobile_layout_puts_the_banner_under_the_header() {
    let mut app = reconnecting_app();
    app.area = (40, 24);
    let yellow = app.shell.palette.yellow;
    // The mobile header is two rows tall.
    let height = 2;
    assert_banner(&mut app, 40, "◐ host-a · reconnecting", height, yellow);
}

#[tokio::test]
async fn the_mobile_switcher_puts_the_banner_on_the_third_row() {
    let mut app = reconnecting_app();
    app.area = (40, 24);
    app.mode = Mode::Navigate;
    let yellow = app.shell.palette.yellow;
    assert_banner(&mut app, 40, "◐ host-a · reconnecting", 2, yellow);
}

#[tokio::test]
async fn an_online_active_machine_renders_no_banner() {
    let mut app = remote_app("connected");
    let backend = draw_to(&mut app, 100, 24);
    let screen = whole(&backend);
    assert!(!screen.contains("host-a ·"), "{screen}");
}

#[tokio::test]
async fn the_local_machine_renders_no_banner_even_while_remotes_reconnect() {
    let mut app = reconnecting_app();
    app.focused = Some("t1".into());
    app.refresh_projection();
    let backend = draw_to(&mut app, 100, 24);
    let screen = whole(&backend);
    assert!(!screen.contains("reconnecting\u{20}"), "{screen}");
    assert!(!row(&backend, 0).contains("· reconnecting"), "{screen}");
}

#[tokio::test]
async fn a_narrow_banner_truncates_inside_its_padding() {
    let mut app = reconnecting_app();
    // 14 columns is the mobile layout: the banner sits under the
    // two-row header, clipped to the frame, never wider.
    let backend = draw_to(&mut app, 14, 24);
    let line = row(&backend, 2);
    let buf = backend.buffer();
    assert_eq!(buf[(0, 2)].bg, app.shell.palette.surface0);
    assert_eq!(buf[(13, 2)].bg, app.shell.palette.surface0);
    assert_eq!(line, " ◐ host-a · r", "{line:?}");
    assert!(!row(&backend, 3).contains('◐'));
}

#[tokio::test]
async fn the_banner_vanishes_without_artefacts_when_the_machine_comes_back() {
    let mut app = remote_app("connecting");
    let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
    term.draw(|f| draw::draw(&mut app, f, Instant::now()))
        .unwrap();
    assert!(row(term.backend(), 0).contains("◐ host-a · connecting"));

    app.view.machines = Some(vec![machine("host-a", "connected")]);
    app.refresh_projection();
    term.draw(|f| draw::draw(&mut app, f, Instant::now()))
        .unwrap();
    let back = term.backend().clone();
    let fresh = draw_to(&mut app, 100, 24);
    assert_eq!(screen_lines(&back), screen_lines(&fresh));
    assert_eq!(back.buffer(), fresh.buffer());
}

#[tokio::test]
async fn state_changes_never_move_selection_or_focus() {
    let mut app = remote_app("connected");
    let focused = app.focused.clone();
    let workspace = app.projection.snapshot.focused_workspace_id.clone();
    let active = app.projection.active_endpoint_id.clone();
    for state in ["connecting", "failed", "connected"] {
        app.view.machines = Some(vec![machine("host-a", state)]);
        app.refresh_projection();
        let _ = draw_to(&mut app, 100, 24);
        assert_eq!(app.focused, focused, "{state}");
        assert_eq!(app.projection.snapshot.focused_workspace_id, workspace);
        assert_eq!(app.projection.active_endpoint_id, active);
    }
    app.view.inventory_mut().set_offline(true);
    app.refresh_projection();
    let _ = draw_to(&mut app, 100, 24);
    assert_eq!(app.focused, focused);
    assert_eq!(app.projection.active_endpoint_id, active);
}

#[tokio::test]
async fn a_notice_card_sits_below_the_banner_and_the_config_diagnostic() {
    let mut app = reconnecting_app();
    app.notice = Some(crate::app::notices::Notice {
        deadline: Instant::now() + std::time::Duration::from_secs(60),
        title: "Heads up".into(),
        body: "body text".into(),
        update: false,
    });
    app.shell.startup_config_diagnostic = Some("config problem".into());
    let backend = draw_to(&mut app, 100, 24);
    let rows = screen_lines(&backend);
    assert!(rows[0].contains("config problem"), "{:?}", rows[0]);
    assert!(rows[1].contains("◐ host-a · reconnecting"), "{:?}", rows[1]);
    assert!(!rows[1].contains("Heads up"), "{:?}", rows[1]);
    assert!(rows[2..].iter().any(|r| r.contains("Heads up")), "{rows:?}");
    let card = rows.iter().position(|r| r.contains("Heads up")).unwrap();
    assert!(card >= 2, "card overlaps the banner at row {card}");
}
