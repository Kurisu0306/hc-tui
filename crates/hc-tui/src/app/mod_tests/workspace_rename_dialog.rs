use super::*;
use crate::app::dialogs::{Body, Target};
use crate::structure::{Adoption, Document};
use crate::testcore;
use hc_vt::{Action, Key, Mods};
use serde_json::json;
use std::collections::BTreeMap;

const OPAQUE_SPACE: &str = "0123456789abcdef0123456789abcdef";

fn pending(app: &mut App) {
    app.open_attach = Arc::new(|_| Box::pin(std::future::pending()));
    app.pane = pane::Pane::new(app.pane_tx.clone(), app.open_attach.clone());
}

fn operations(app: &mut App) -> mpsc::Receiver<testcore::FakeCore> {
    let (accepted, rx) = mpsc::channel(4);
    let (rpc, _sub) = testcore::openers(accepted);
    app.set_operations(rpc);
    app.view.core.as_mut().unwrap().id = "core-fake-1".into();
    rx
}

async fn settle(app: &mut App) {
    let result = tokio::time::timeout(
        testcore::DEADLINE,
        App::operation_result(&mut app.operations),
    )
    .await
    .unwrap();
    app.on_operation(result);
}

fn press(key: Key) -> input::TerminalKey {
    term_key(key, Mods::NONE, Action::Press)
}

fn clear_rename(app: &mut App) {
    app.dialog_key(&term_key(Key::Char('c'), Mods::CTRL, Action::Press));
}

fn automatic_workspace_app(folder: &str) -> (App, String, String) {
    let mut term = crate::sidebar::fixture::term("t1");
    term.pid = Some(1);
    term.cwd = format!("/home/user/{folder}");
    term.labels
        .insert("herdr.space".into(), OPAQUE_SPACE.into());
    term.labels.insert("herdr.tab".into(), "tab-1".into());
    let ws_id = format!("space:{}:{OPAQUE_SPACE}", OPAQUE_SPACE.len());
    let key = format!("0:/{ws_id}");
    let own = Document {
        adoptions: BTreeMap::from([(
            key.clone(),
            Adoption {
                machine: None,
                space: OPAQUE_SPACE.into(),
                tabs: BTreeMap::new(),
                name: folder.into(),
                custom_label: false,
                extra: BTreeMap::new(),
            },
        )]),
        ..Default::default()
    };
    let mut app = app_with_terms(vec![term]);
    pending(&mut app);
    app.view.documents_mut().insert(
        super::super::shared::key(),
        Arc::new(hc_proto::watch::Document {
            value: serde_json::to_value(&own).unwrap(),
            version: 1,
            ..Default::default()
        }),
    );
    app.refresh_projection();
    let ws = &app.projection.snapshot.workspaces[0];
    assert_eq!(ws.workspace_id, ws_id);
    assert_eq!(ws.label, folder);
    assert!(!ws.custom_label);
    (app, ws_id, key)
}

fn custom_workspace_app(label: &str) -> (App, String, String) {
    let mut app = app_with_spaces(&[("t1", label)]);
    pending(&mut app);
    let ws = &app.projection.snapshot.workspaces[0];
    assert_eq!(ws.label, label);
    assert!(ws.custom_label);
    let ws_id = ws.workspace_id.clone();
    let key = format!("0:/{ws_id}");
    (app, ws_id, key)
}

#[track_caller]
fn open_workspace_rename(app: &mut App, ws_id: &str, expected_label: &str, expected_custom: bool) {
    app.rename_workspace_for(ws_id);
    let dialog = app.dialog.as_ref().expect("rename dialog should open");
    let Target::Workspace { proposal, .. } = &dialog.target else {
        panic!("expected workspace rename dialog target");
    };
    assert_eq!(proposal.name, expected_label);
    assert_eq!(proposal.custom_label, expected_custom);
    let Body::Rename(rename) = &dialog.body else {
        panic!("expected rename dialog body");
    };
    assert_eq!(rename.input.as_str(), expected_label);
}

#[tokio::test]
async fn automatic_workspace_unchanged_enter_closes_without_renaming() {
    let (mut app, ws_id, _) = automatic_workspace_app("acme-shop");
    let mut rx = operations(&mut app);
    open_workspace_rename(&mut app, &ws_id, "acme-shop", false);

    app.dialog_key(&press(Key::Enter));

    assert!(app.dialog.is_none());
    assert_eq!(
        app.pending_actions, 0,
        "unchanged Enter on automatic workspace must not submit RenameSpace"
    );
    assert!(app.notice.is_none());
    tokio::task::yield_now().await;
    assert!(rx.try_recv().is_err());

    let mut term = app.view.inventory.get("t1").unwrap().clone();
    term.cwd = "/home/user/core-api".into();
    let seq = app.view.inventory.seq() + 1;
    app.view.inventory_mut().replace(seq, vec![term]);
    app.reconcile_published_view();
    assert_eq!(app.projection.snapshot.workspaces[0].label, "core-api");
    assert!(!app.projection.snapshot.workspaces[0].custom_label);
}

#[tokio::test]
async fn automatic_workspace_surrounding_whitespace_closes_without_renaming() {
    let (mut app, ws_id, _) = automatic_workspace_app("acme-shop");
    let mut rx = operations(&mut app);
    open_workspace_rename(&mut app, &ws_id, "acme-shop", false);

    app.dialog_key(&press(Key::Home));
    app.insert_dialog_text(" ");
    app.dialog_key(&press(Key::End));
    app.insert_dialog_text(" ");
    let Body::Rename(rename) = &app.dialog.as_ref().unwrap().body else {
        panic!("expected rename dialog body");
    };
    assert_eq!(rename.input.as_str(), " acme-shop ");

    app.dialog_key(&press(Key::Enter));

    assert!(app.dialog.is_none());
    assert_eq!(
        app.pending_actions, 0,
        "whitespace-padded unchanged Enter on automatic workspace must not submit RenameSpace"
    );
    assert!(app.notice.is_none());
    tokio::task::yield_now().await;
    assert!(rx.try_recv().is_err());

    let (mut app, ws_id, _) = automatic_workspace_app(" acme-shop ");
    let mut rx = operations(&mut app);
    open_workspace_rename(&mut app, &ws_id, " acme-shop ", false);
    app.dialog_key(&press(Key::Enter));
    assert!(app.dialog.is_none());
    assert_eq!(app.pending_actions, 0);
    assert!(app.notice.is_none());
    tokio::task::yield_now().await;
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn automatic_workspace_edited_label_emits_trimmed_custom_rename() {
    let (mut app, ws_id, key) = automatic_workspace_app("acme-shop");
    let mut rx = operations(&mut app);
    open_workspace_rename(&mut app, &ws_id, "acme-shop", false);

    clear_rename(&mut app);
    app.insert_dialog_text(" core-api ");

    let server = tokio::spawn(async move {
        let mut core = rx.recv().await.unwrap();
        core.read_hello().await;
        core.answer_hello(true, &["doc.get", "doc.set"], &[]).await;
        let read = core.read_request().await;
        assert_eq!(read["method"], "doc.get");
        core.reply(&read["id"], json!({"value": null, "version": 0}))
            .await;
        let write = core.read_request().await;
        assert_eq!(write["method"], "doc.set");
        let adoption = &write["params"]["value"]["adoptions"][&key];
        assert_eq!(adoption["name"], "core-api");
        assert_eq!(adoption["custom_label"], true);
        core.reply(&write["id"], json!({"version": 1})).await;
    });

    app.dialog_key(&press(Key::Enter));
    assert!(app.dialog.is_none());
    assert_eq!(app.pending_actions, 1);

    settle(&mut app).await;
    assert_eq!(app.pending_actions, 0);
    assert!(app.notice.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn custom_workspace_unchanged_enter_preserves_rename_submission() {
    let (mut app, ws_id, key) = custom_workspace_app("acme-shop");
    let mut rx = operations(&mut app);
    open_workspace_rename(&mut app, &ws_id, "acme-shop", true);

    let server = tokio::spawn(async move {
        let mut core = rx.recv().await.unwrap();
        core.read_hello().await;
        core.answer_hello(true, &["doc.get", "doc.set"], &[]).await;
        let read = core.read_request().await;
        assert_eq!(read["method"], "doc.get");
        core.reply(&read["id"], json!({"value": null, "version": 0}))
            .await;
        let write = core.read_request().await;
        assert_eq!(write["method"], "doc.set");
        let adoption = &write["params"]["value"]["adoptions"][&key];
        assert_eq!(adoption["name"], "acme-shop");
        assert_eq!(adoption["custom_label"], true);
        core.reply(&write["id"], json!({"version": 1})).await;
    });

    app.dialog_key(&press(Key::Enter));
    assert!(app.dialog.is_none());
    assert_eq!(app.pending_actions, 1);

    settle(&mut app).await;
    assert_eq!(app.pending_actions, 0);
    assert!(app.notice.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn empty_and_whitespace_submits_close_without_renaming_or_resetting() {
    for (custom, replacement) in [(false, ""), (false, "   "), (true, ""), (true, "   ")] {
        let (mut app, ws_id, _) = if custom {
            custom_workspace_app("acme-shop")
        } else {
            automatic_workspace_app("acme-shop")
        };
        let mut rx = operations(&mut app);
        open_workspace_rename(&mut app, &ws_id, "acme-shop", custom);

        clear_rename(&mut app);
        if !replacement.is_empty() {
            app.insert_dialog_text(replacement);
        }
        app.dialog_key(&press(Key::Enter));

        assert!(app.dialog.is_none());
        assert_eq!(app.pending_actions, 0);
        assert!(app.notice.is_none());
        tokio::task::yield_now().await;
        assert!(rx.try_recv().is_err());
        assert_eq!(app.projection.snapshot.workspaces[0].label, "acme-shop");
        assert_eq!(app.projection.snapshot.workspaces[0].custom_label, custom);
    }
}
