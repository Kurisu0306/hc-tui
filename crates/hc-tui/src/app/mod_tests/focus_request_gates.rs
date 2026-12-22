//! Focus requests are dropped while any UI state that takes input is open,
//! and a dropped request is not replayed once that state closes.

use super::focus_request::{pending, publish_focus_doc};
use super::*;
use crate::chrome::global_menu::GlobalMenu;
use crate::chrome::menu::{ContextMenu, ContextMenuTarget};
use crate::chrome::worktree::{WorktreeOverlay, WorktreeRemove};
use crate::file_links::FileLink;
use crate::input::KeybindAction as A;
use hc_vt::{Action, Key, Mods};
use serde_json::{Value, json};

fn ready() -> App {
    let mut app = app_with_spaces(&[("t1", "acme-shop"), ("t2", "docs")]);
    pending(&mut app);
    app.focused = Some("t1".into());
    app.refresh_projection();
    publish_focus_doc(&mut app, Value::Null, 1);
    app
}

fn request_t2(app: &mut App, id: &str, version: u64) {
    publish_focus_doc(
        app,
        json!({"schema": 1, "id": id, "target": {"terminal": "t2"}}),
        version,
    );
}

fn file_preview(app: &mut App) {
    app.file_preview = Some(super::super::file_preview::FilePreviewModal {
        seq: 1,
        machine: None,
        raw_path: "notes.md".into(),
        resolved_path: "/home/user/notes.md".into(),
        cwd: Some("/home/user".into()),
        home: Some("/home/user".into()),
        link: FileLink {
            raw: "notes.md".into(),
            path: "notes.md".into(),
            line: None,
            end_line: None,
            column: None,
        },
        status: super::super::file_preview::FilePreviewStatus::Loading,
        scroll: 0,
        horiz_scroll: 0,
        wrap: true,
        search_focused: false,
        query: Default::default(),
        matches: Vec::new(),
        active_match: None,
        pending_center_target: false,
        copied_badge: false,
    });
}

fn popup(app: &mut App) {
    let pane = pane::Pane::new(app.pane_tx.clone(), app.open_attach.clone());
    app.popup = Some(popup::PopupState {
        pane,
        terminal: "t2".into(),
        width: None,
        height: None,
        owner_tab: app.projection.snapshot.focused_tab_id.clone(),
        persistent: false,
        key: None,
        created_ms: 1,
        seen: false,
        worker: None,
    });
}

fn worktree(app: &mut App) {
    app.worktree = Some(WorktreeOverlay::Remove(WorktreeRemove {
        workspace_id: "w1".into(),
        machine: None,
        repo_root: "/home/user/acme".into(),
        path: "/home/user/.herdr/worktrees/acme/feat-x".into(),
        dirty: false,
        unpushed: Vec::new(),
        submodules: 0,
        locked: None,
        force_confirmation: false,
        error: None,
        removing: false,
    }));
}

fn context_menu(app: &mut App) {
    let workspace_id = app.projection.snapshot.workspaces[0].workspace_id.clone();
    app.menu = Some(ContextMenu {
        target: ContextMenuTarget::Pane {
            pane_id: "t1".into(),
            workspace_id,
            source_pane_id: None,
            has_manual_label: false,
            right_click_passthrough: false,
            select_reporting_panes: false,
        },
        x: 0,
        y: 0,
        highlighted: 0,
    });
}

/// Opens one blocking UI state.
type Opener = fn(&mut App);

/// Every state followcat's scope lists in #157, plus an armed prefix chord.
fn blockers() -> Vec<(&'static str, Opener)> {
    vec![
        ("keyboard lock", |a| a.keyboard_locked = true),
        ("copy mode", |a| a.mode = Mode::Copy),
        ("navigate mode", |a| a.mode = Mode::Navigate),
        ("resize mode", |a| a.on_action(A::EnterResizeMode, 120)),
        ("prefix chord", |a| {
            let key = term_key(Key::Char('b'), Mods::CTRL, Action::Press);
            a.on_input(UiEvent::Key(key), 120);
        }),
        ("dialog", |a| a.on_action(A::RenameTab, 120)),
        ("worktree", worktree),
        ("settings", |a| a.on_action(A::Settings, 120)),
        ("navigator", |a| a.on_action(A::OpenNavigator, 120)),
        ("machines", |a| a.on_action(A::Machines, 120)),
        ("file preview", file_preview),
        ("help", |a| a.on_action(A::Help, 120)),
        ("popup", popup),
        ("peek", |a| a.open_peek("t2".into())),
        ("update modal", |a| {
            a.update_latest = Some("9.9.9".into());
            a.running_exe = Some(std::path::PathBuf::from("/nonexistent-hc-dir/hc-tui"));
            a.open_update();
        }),
        ("global menu", |a| {
            a.global_menu = Some(GlobalMenu { highlighted: 0 })
        }),
        ("context menu", context_menu),
    ]
}

#[tokio::test]
async fn a_request_applies_when_nothing_blocks_it() {
    let mut app = ready();
    request_t2(&mut app, "req-1", 2);
    assert_eq!(app.focused.as_deref(), Some("t2"));
}

#[tokio::test]
async fn every_blocking_state_drops_the_request_without_replay() {
    for (name, open) in blockers() {
        let mut app = ready();
        open(&mut app);
        request_t2(&mut app, "req-1", 2);
        assert_eq!(app.focused.as_deref(), Some("t1"), "{name} must block");
        assert_eq!(
            app.last_applied_focus_id.as_deref(),
            Some("req-1"),
            "{name}: a dropped id still counts as seen"
        );
    }
}
