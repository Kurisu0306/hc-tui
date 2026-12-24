//! hc-tui only: the machines popup (`prefix+m`) lists every machine with
//! its live state. What `Enter` does there is in `machines_login`.
use super::endpoint_nav::{app_multi, remote, spaced_term};
use super::m4s2::{operations, pending};
use super::machine_new_workspace::{serve_create, settle};
use super::*;
use crate::sidebar::fixture::machine;
use hc_vt::{Action, Key, Mods};

fn key(app: &mut App, key: Key, mods: Mods) {
    app.on_input(input::UiEvent::Key(term_key(key, mods, Action::Press)), 80);
}

pub(super) fn press(app: &mut App, code: Key) {
    key(app, code, Mods::NONE);
}

/// Local plus `host-a` (connected), `host-b` (unreachable), `host-c`
/// (needs a login) and `host-d` (connecting).
pub(super) fn fleet() -> App {
    let mut app = app_multi(
        vec![spaced_term("t1", "one")],
        vec![
            machine("host-a", "connected"),
            machine("host-b", "unreachable"),
            machine("host-c", "needs_login"),
            machine("host-d", "connecting"),
        ],
    );
    pending(&mut app);
    app.area = (80, 24);
    app
}

pub(super) fn open_popup(app: &mut App) {
    key(app, Key::Char('b'), Mods::CTRL);
    press(app, Key::Char('m'));
}

/// The popup's rows as drawn: each row's cells, trimmed.
pub(super) fn rows(app: &mut App) -> Vec<String> {
    let backend = draw_to(app, 80, 24);
    app.hit_map
        .machine_rows
        .iter()
        .map(|(rect, _)| {
            (rect.x..rect.right())
                .map(|x| backend.buffer()[(x, rect.y)].symbol())
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// Moves the highlight down to the row `steps` below Local.
pub(super) fn select(app: &mut App, steps: usize) {
    for _ in 0..steps {
        press(app, Key::ArrowDown);
    }
}

pub(super) fn selected(app: &App) -> crate::chrome::snapshot::ClientEndpointId {
    app.machines.as_ref().expect("popup open").selected.clone()
}

#[tokio::test]
async fn prefix_m_lists_every_machine_local_first_with_its_state() {
    let mut app = fleet();
    open_popup(&mut app);
    assert_eq!(
        rows(&mut app),
        [
            "Local ● online",
            "host-a ● online",
            "host-b · unreachable",
            "host-c ! needs login",
            "host-d ◐ connecting",
        ]
    );
    let screen = screen_lines(&draw_to(&mut app, 80, 24)).join("\n");
    assert!(screen.contains("esc close"), "{screen}");
}

/// The popup's bottom line with the highlight `steps` below Local.
fn hint(app: &mut App, steps: usize) -> &'static str {
    open_popup(app);
    select(app, steps);
    let screen = screen_lines(&draw_to(app, 80, 24)).join("\n");
    press(app, Key::Escape);
    [
        "n workspace · esc close",
        "enter log in · esc close",
        "enter connect · esc close",
        "esc close",
    ]
    .into_iter()
    .find(|hint| screen.contains(hint))
    .unwrap_or_else(|| panic!("no hint:\n{screen}"))
}

#[tokio::test]
async fn the_hint_says_what_enter_does_on_the_highlighted_machine() {
    let mut app = fleet();
    // Local and host-a (online): nothing to do.
    for steps in [0, 1] {
        assert_eq!(
            hint(&mut app, steps),
            "n workspace · esc close",
            "row {steps}"
        );
    }
    // host-b (unreachable), host-c (needs a login), host-d (connecting):
    // `n` does nothing there, so the hint leaves it out.
    for steps in [2, 3, 4] {
        assert_eq!(
            hint(&mut app, steps),
            "enter log in · esc close",
            "row {steps}"
        );
    }
    let mut via = machine("host-b", "unreachable");
    via.via = true;
    app.view.machines = Some(vec![via]);
    app.refresh_projection();
    assert_eq!(hint(&mut app, 1), "enter connect · esc close");
}

#[tokio::test]
async fn the_hint_leaves_n_out_while_the_core_link_is_down() {
    let mut app = fleet();
    // A down stream link makes every remote read as reconnecting and
    // takes `n` with it, on Local and the remotes.
    app.view.rpc = hc_proto::watch::Link::Offline {
        attempt: 2,
        error: "closed".into(),
    };
    app.refresh_projection();
    open_popup(&mut app);
    let screen = screen_lines(&draw_to(&mut app, 80, 24)).join("\n");
    assert!(screen.contains("esc close"), "{screen}");
    assert!(!screen.contains("n workspace"), "{screen}");
}

#[tokio::test]
async fn the_rows_follow_the_machine_states_while_open() {
    let mut app = fleet();
    open_popup(&mut app);
    app.view.machines = Some(vec![machine("host-b", "connected")]);
    app.refresh_projection();
    assert_eq!(rows(&mut app), ["Local ● online", "host-b ● online"]);
}

#[tokio::test]
async fn arrows_and_j_k_move_the_highlight_and_stop_at_the_ends() {
    let mut app = fleet();
    open_popup(&mut app);
    press(&mut app, Key::ArrowUp);
    assert_eq!(
        selected(&app),
        crate::chrome::snapshot::ClientEndpointId::Local
    );
    press(&mut app, Key::Char('j'));
    press(&mut app, Key::ArrowDown);
    assert_eq!(selected(&app), remote("host-b"));
    press(&mut app, Key::Char('k'));
    assert_eq!(selected(&app), remote("host-a"));
    select(&mut app, 9);
    assert_eq!(selected(&app), remote("host-d"));
}

#[tokio::test]
async fn esc_closes_the_popup() {
    let mut app = fleet();
    open_popup(&mut app);
    press(&mut app, Key::Escape);
    assert!(app.machines.is_none());
    let screen = screen_lines(&draw_to(&mut app, 80, 24)).join("\n");
    assert!(!screen.contains("esc close"), "{screen}");
}

#[tokio::test]
async fn a_short_screen_scrolls_to_keep_the_highlight_visible() {
    let mut app = fleet();
    app.area = (80, 7);
    open_popup(&mut app);
    select(&mut app, 4);
    draw_to(&mut app, 80, 7);
    assert!(
        app.hit_map
            .machine_rows
            .iter()
            .any(|(_, id)| *id == remote("host-d"))
    );
}

#[tokio::test]
async fn enter_on_local_or_an_online_machine_sends_nothing() {
    // Local, host-a (online).
    for steps in [0, 1] {
        let mut app = fleet();
        let _rx = operations(&mut app);
        open_popup(&mut app);
        select(&mut app, steps);
        press(&mut app, Key::Enter);
        assert_eq!(app.pending_actions, 0, "row {steps}");
        assert!(app.popup_pending.is_none(), "row {steps}");
        assert!(app.machines.is_some(), "row {steps}");
    }
}

/// The cells of the first row showing `text`, from where it starts.
fn cells_of(backend: &ratatui::backend::TestBackend, text: &str) -> Vec<ratatui::buffer::Cell> {
    let buf = backend.buffer();
    let area = buf.area;
    for y in 0..area.height {
        let row: String = (0..area.width).map(|x| buf[(x, y)].symbol()).collect();
        if let Some(at) = row.find(text) {
            let start = row[..at].chars().count() as u16;
            let len = text.chars().count() as u16;
            return (start..start + len).map(|x| buf[(x, y)].clone()).collect();
        }
    }
    panic!("no {text:?} on screen");
}

#[tokio::test]
async fn a_notice_raised_while_the_popup_is_open_is_drawn_undimmed_above_it() {
    let mut app = fleet();
    app.show_notice("Action failed", "machine.connect failed");
    let plain = cells_of(&draw_to(&mut app, 80, 24), "Action failed");
    open_popup(&mut app);
    let over_popup = cells_of(&draw_to(&mut app, 80, 24), "Action failed");
    assert_eq!(over_popup, plain);
}

#[tokio::test]
async fn n_on_a_connected_machine_creates_a_workspace_on_it_and_closes() {
    let mut app = fleet();
    let rx = operations(&mut app);
    open_popup(&mut app);
    // host-a is one step down and online.
    select(&mut app, 1);
    press(&mut app, Key::Char('n'));
    assert!(app.machines.is_none(), "the popup closes for the prompt");
    let server = tokio::spawn(serve_create(rx));
    settle(&mut app).await;
    assert_eq!(app.pending_actions, 0);
    assert!(app.notice.is_none());

    let params = server.await.unwrap();
    assert_eq!(params["on"], "host-a", "created on the machine: {params}");
}

#[tokio::test]
async fn n_on_local_creates_without_a_target_machine() {
    let mut app = fleet();
    let rx = operations(&mut app);
    open_popup(&mut app);
    press(&mut app, Key::Char('n'));
    assert!(app.machines.is_none());
    let server = tokio::spawn(serve_create(rx));
    settle(&mut app).await;
    assert_eq!(app.pending_actions, 0);
    assert!(app.notice.is_none());

    let params = server.await.unwrap();
    assert!(params.get("on").is_none(), "Local has no `on`: {params}");
}

#[tokio::test]
async fn n_on_a_machine_that_is_not_online_does_nothing() {
    // host-b (unreachable), host-c (needs a login), host-d (connecting):
    // log in with Enter is the way in, not a workspace on a dead link.
    for steps in [2usize, 3, 4] {
        let mut app = fleet();
        let _rx = operations(&mut app);
        open_popup(&mut app);
        select(&mut app, steps);
        press(&mut app, Key::Char('n'));
        assert!(app.machines.is_some(), "row {steps}");
        assert_eq!(app.pending_actions, 0, "row {steps}");
        assert!(app.notice.is_none(), "row {steps}");
    }
}
