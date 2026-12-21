//! Tests for herdr peer-to-peer network machines, non-SSH states
//! (`blocked`, `inbound_only`, `needs_update`), and `--hidden` (`temporary`) hiding.

use super::endpoint_nav::{app_multi, remote, spaced_term};
use super::floats::settle;
use super::m4s2::{operations, pending};
use super::machines_login::one_request;
use super::machines_popup::{open_popup, press, rows, select};
use super::*;
use crate::chrome::render::MachineHit;
use crate::chrome::snapshot::ClientEndpointId;
use crate::sidebar::fixture::{agent, machine};
use hc_vt::Key;
use ratatui::layout::Rect;
use serde_json::json;

fn machine_menu_labels(app: &mut App, id: ClientEndpointId) -> Vec<&'static str> {
    app.hit_map.machines = vec![MachineHit {
        rect: Rect::new(0, 0, 12, 1),
        status_badge: Rect::default(),
        collapse_toggle: Rect::default(),
        endpoint_id: id,
    }];
    app.context_menu_press((1, 0));
    let labels = app
        .menu
        .as_ref()
        .expect("machine menu")
        .items()
        .iter()
        .map(|item| item.label)
        .collect();
    app.menu = None;
    labels
}

#[tokio::test]
async fn network_machine_connects_instead_of_running_ssh_login() {
    for state in ["unreachable", "connecting"] {
        let mut net = machine("peer-a", state);
        net.network = true;
        let mut app = app_multi(vec![], vec![net]);
        pending(&mut app);
        app.area = (80, 24);
        assert!(
            !machine_menu_labels(&mut app, remote("peer-a")).contains(&"Log in"),
            "network peer must never offer SSH Log in ({state})"
        );
        let rx = operations(&mut app);
        let server = tokio::spawn(one_request(rx, "machine.connect", json!({})));
        open_popup(&mut app);
        select(&mut app, 1);
        let screen = screen_lines(&draw_to(&mut app, 80, 24)).join("\n");
        assert!(screen.contains("enter connect · esc close"), "{screen}");
        press(&mut app, Key::Enter);
        assert!(app.popup_pending.is_none(), "{state}");
        settle(&mut app).await;
        assert_eq!(server.await.unwrap(), json!({"machine": "peer-a"}));
    }
}

#[tokio::test]
async fn blocked_inbound_only_and_needs_update_take_no_enter_or_login_action() {
    for (state, expected_badge) in [
        ("blocked", "peer-a · blocked"),
        ("inbound_only", "peer-a · inbound only"),
        ("needs_update", "peer-a · needs update"),
    ] {
        for network in [false, true] {
            let mut m = machine("peer-a", state);
            m.network = network;
            let mut app = app_multi(vec![], vec![m]);
            pending(&mut app);
            app.area = (80, 24);
            let _rx = operations(&mut app);
            assert!(
                !machine_menu_labels(&mut app, remote("peer-a")).contains(&"Log in"),
                "{state} (network={network}) must not offer Log in"
            );
            open_popup(&mut app);
            select(&mut app, 1);
            assert_eq!(rows(&mut app), ["Local ● online", expected_badge]);
            let screen = screen_lines(&draw_to(&mut app, 80, 24)).join("\n");
            assert!(screen.contains("esc close"), "{screen}");
            assert!(!screen.contains("enter log in"), "{screen}");
            assert!(!screen.contains("enter connect"), "{screen}");
            press(&mut app, Key::Enter);
            assert_eq!(app.pending_actions, 0, "{state} (network={network})");
            assert!(app.popup_pending.is_none(), "{state} (network={network})");
            assert!(app.machine_login.is_none(), "{state} (network={network})");
        }
    }
}

#[tokio::test]
async fn hidden_machines_are_omitted_from_sidebar_and_popup_unless_focused() {
    let mut hidden = machine("sandbox-1", "connected");
    hidden.temporary = true;
    let visible = machine("host-a", "connected");
    let mut app = app_multi(
        vec![
            spaced_term("t1", "local-space"),
            agent("sandbox-1/t2", "working"),
            spaced_term("host-a/t3", "remote-space"),
        ],
        vec![hidden, visible],
    );
    pending(&mut app);
    app.area = (80, 24);

    // Hidden machine and its sandbox agent do not appear in endpoints or popup.
    assert!(
        !app.projection
            .endpoints
            .iter()
            .any(|e| e.endpoint_id == remote("sandbox-1"))
    );
    open_popup(&mut app);
    assert_eq!(rows(&mut app), ["Local ● online", "host-a ● online"]);
    press(&mut app, Key::Escape);

    // Explicitly focusing a terminal on the hidden machine keeps it visible
    // so the active view is never orphaned.
    app.focused = Some("sandbox-1/t2".into());
    app.refresh_projection();
    assert!(
        app.projection
            .endpoints
            .iter()
            .any(|e| e.endpoint_id == remote("sandbox-1"))
    );
}
