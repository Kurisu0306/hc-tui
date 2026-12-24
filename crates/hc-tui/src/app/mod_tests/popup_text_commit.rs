//! Host-committed text (`host_text_commit` under Kitty report-all) must go to
//! any open popup terminal — ephemeral one-shot popups and persistent floats,
//! not only worker popups and machine-login popups — and must never leak
//! through non-text modal overlays to the pane behind.
use super::floats::{base_terms, ephemeral, float_term, pending, publish, spawn_shown};
use super::*;
use crate::chrome::global_menu::GlobalMenu;
use crate::chrome::menu::{ContextMenu, ContextMenuTarget};
use crate::sidebar::fixture::term;
use hc_vt::{Action, Key, Mods};

fn committed_key(ch: char) -> input::TerminalKey {
    let mut key = input::TerminalKey::new(hc_vt::KeyInput {
        key: Key::Char(ch),
        mods: Mods::NONE,
        action: Action::Press,
    });
    let s = ch.to_string();
    key.vt_bytes = s.as_bytes().to_vec();
    key.text_commit = Some(s);
    key
}

fn app_with_t1() -> App {
    let mut app = app();
    pending(&mut app);
    let mut t1 = term("t1");
    t1.created_ms = 1;
    publish(&mut app, vec![t1]);
    app.focused = Some("t1".into());
    app.sync_target();
    app
}

#[tokio::test]
async fn committed_text_goes_to_an_ephemeral_popup() {
    let mut app = app_with_t1();
    app.run_custom_command(&ephemeral("cat"));
    app.on_popup_spawned("t9".into(), 9);
    let mut pop = term("t9");
    pop.created_ms = 9;
    let mut t1 = term("t1");
    t1.created_ms = 1;
    publish(&mut app, vec![t1, pop]);

    app.host_reports_all_keys = true;
    app.host_reports_key_releases = true;
    app.on_key(committed_key('界'), 80);
    app.on_key(committed_key('e'), 80);

    let popup = app.popup.as_ref().expect("ephemeral popup");
    assert_eq!(popup.pane.pending_encoded(), "界e".as_bytes());
    assert!(app.pane.pending_encoded().is_empty());
}

#[tokio::test]
async fn committed_text_goes_to_a_persistent_float() {
    let mut app = app();
    pending(&mut app);
    publish(&mut app, base_terms());
    app.focused = Some("t1".into());
    app.sync_target();
    let owner = app.focused_owner_key().expect("focused tab");
    spawn_shown(&mut app, "t9", 9);
    let mut terms = base_terms();
    terms.push(float_term("t9", &owner, 9));
    publish(&mut app, terms);

    app.host_reports_all_keys = true;
    app.on_key(committed_key('界'), 80);

    let popup = app.popup.as_ref().expect("persistent float");
    assert_eq!(popup.pane.pending_encoded(), "界".as_bytes());
    assert!(app.pane.pending_encoded().is_empty());
}

#[tokio::test]
async fn non_text_modal_overlays_do_not_leak_committed_or_pasted_text_to_pane() {
    let setup = || {
        let mut app = app_with_t1();
        app.host_reports_all_keys = true;
        app.host_reports_key_releases = true;
        app
    };

    // 1. Pending popup (still opening).
    {
        let mut app = setup();
        app.run_custom_command(&ephemeral("cat"));
        assert!(app.popup_pending.is_some());
        assert_eq!(app.host_text_commit(&committed_key('界')), None);
        app.on_key(committed_key('界'), 80);
        app.on_input(input::UiEvent::Text("中".into()), 80);
        app.on_input(input::UiEvent::Paste(b"paste".to_vec()), 80);
        assert!(app.pane.pending_encoded().is_empty());
        assert!(!app.pane.pending_has_paste());
    }

    // 2. Peek overlay (observe-only).
    {
        let mut app = setup();
        app.open_peek("t1".into());
        assert!(app.peek.is_some());
        assert_eq!(app.host_text_commit(&committed_key('界')), None);
        app.on_key(committed_key('界'), 80);
        assert!(app.pane.pending_encoded().is_empty());
    }

    // 3. Context menu.
    {
        let mut app = setup();
        app.menu = Some(ContextMenu {
            target: ContextMenuTarget::Machine {
                name: None,
                connected: true,
                can_log_in: false,
            },
            x: 0,
            y: 0,
            highlighted: 0,
        });
        assert_eq!(app.host_text_commit(&committed_key('界')), None);
        app.on_key(committed_key('界'), 80);
        app.on_input(input::UiEvent::Text("中".into()), 80);
        app.on_input(input::UiEvent::Paste(b"paste".to_vec()), 80);
        assert!(app.pane.pending_encoded().is_empty());
        assert!(!app.pane.pending_has_paste());
    }

    // 4. Global command menu.
    {
        let mut app = setup();
        app.global_menu = Some(GlobalMenu { highlighted: 0 });
        assert_eq!(app.host_text_commit(&committed_key('界')), None);
        app.on_key(committed_key('界'), 80);
        app.on_input(input::UiEvent::Text("中".into()), 80);
        app.on_input(input::UiEvent::Paste(b"paste".to_vec()), 80);
        assert!(app.pane.pending_encoded().is_empty());
        assert!(!app.pane.pending_has_paste());
    }

    // 5. Update modal.
    {
        let mut app = setup();
        app.update_latest = Some("9.9.9".into());
        app.running_exe = Some(std::path::PathBuf::from("/nonexistent-hc-dir/hc-tui"));
        app.open_update();
        assert!(app.update_modal.is_some());
        assert_eq!(app.host_text_commit(&committed_key('界')), None);
        app.on_key(committed_key('界'), 80);
        assert!(app.pane.pending_encoded().is_empty());
    }
}
