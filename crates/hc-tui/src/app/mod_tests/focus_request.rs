use super::*;
use hc_proto::watch::{DocKey, Document};
use serde_json::{Value, json};

pub(super) fn pending(app: &mut App) {
    app.open_attach = Arc::new(|_| Box::pin(std::future::pending()));
    app.pane = pane::Pane::new(app.pane_tx.clone(), app.open_attach.clone());
}

pub(super) fn publish_focus_doc_state(
    app: &mut App,
    value: Value,
    version: u64,
    read: bool,
    fetching: bool,
    error: Option<&str>,
) {
    app.view.documents_mut().insert(
        DocKey {
            machine: None,
            name: FOCUS_DOC_NAME.into(),
        },
        Arc::new(Document {
            value,
            version,
            read,
            fetching,
            error: error.map(str::to_owned),
        }),
    );
    app.reconcile_published_view();
}

pub(super) fn publish_focus_doc(app: &mut App, value: Value, version: u64) {
    publish_focus_doc_state(app, value, version, true, false, None);
}

#[tokio::test]
async fn unfetched_placeholder_does_not_bypass_startup_baseline() {
    let mut app = app_with_spaces(&[("t1", "acme-shop"), ("t2", "docs")]);
    pending(&mut app);
    app.focused = Some("t1".into());
    app.refresh_projection();

    // Unfetched placeholder published before doc.get completes must not mark baseline.
    publish_focus_doc_state(&mut app, Value::Null, 0, false, false, None);
    assert!(!app.focus_request_initialized);
    assert_eq!(app.focused.as_deref(), Some("t1"));

    // First real fetched doc is recorded as baseline and NOT applied.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-0", "target": {"terminal": "t2"}}),
        1,
    );
    assert!(app.focus_request_initialized);
    assert_eq!(app.focused.as_deref(), Some("t1"));

    // Subsequent new ID applies silently.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-1", "target": {"terminal": "t2"}}),
        2,
    );
    assert_eq!(app.focused.as_deref(), Some("t2"));
    assert!(app.notice.is_none());
}

#[tokio::test]
async fn core_change_rebaselines_without_applying_stale_request() {
    let mut app = app_with_spaces(&[("t1", "acme-shop"), ("t2", "docs")]);
    pending(&mut app);
    app.focused = Some("t1".into());
    app.refresh_projection();
    publish_focus_doc(&mut app, Value::Null, 1);

    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-1", "target": {"terminal": "t2"}}),
        2,
    );
    assert_eq!(app.focused.as_deref(), Some("t2"));

    // Switch to another core whose document already holds a different ID.
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.view.core = Some(hc_proto::hello::CoreInfo {
        id: "id-host-b".into(),
        name: "host-b".into(),
        hostname: None,
    });
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-old-on-b", "target": {"terminal": "t2"}}),
        1,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));
}

#[tokio::test]
async fn focus_request_supports_one_based_index_and_space_tab_names() {
    let mut app = app_with_spaces(&[("t1", "acme-shop"), ("t2", "docs")]);
    pending(&mut app);
    let mut terms = app
        .view
        .inventory
        .terminals()
        .values()
        .cloned()
        .collect::<Vec<_>>();
    for t in &mut terms {
        t.argv = vec!["claude".into()];
        t.status = Some(serde_json::from_value(json!({"state": "idle"})).unwrap());
    }
    app.view.inventory_mut().replace(2, terms);
    app.focused = Some("t1".into());
    app.refresh_projection();
    publish_focus_doc(&mut app, Value::Null, 1);

    // Index 0 is invalid (1-based) and ignored.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-zero", "target": {"index": 0}}),
        2,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));

    // Index 2 focuses the second agent.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-idx-2", "target": {"index": 2}}),
        3,
    );
    assert_eq!(app.focused.as_deref(), Some("t2"));

    // Space name switches back to acme-shop.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-space", "target": {"space": "acme-shop"}}),
        4,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));

    // Space + tab name.
    let docs_tab = app
        .projection
        .snapshot
        .tabs
        .iter()
        .find(|t| {
            app.projection
                .snapshot
                .panes
                .iter()
                .any(|p| p.tab_id == t.tab_id && p.pane_id == "t2")
        })
        .unwrap()
        .label
        .clone();
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-space-tab", "target": {"space": "docs", "tab": docs_tab}}),
        5,
    );
    assert_eq!(app.focused.as_deref(), Some("t2"));
}

#[tokio::test]
async fn focus_request_ignored_when_locked_non_normal_prefix_or_modal_open() {
    let mut app = app_with_spaces(&[("t1", "acme-shop"), ("t2", "docs")]);
    pending(&mut app);
    app.focused = Some("t1".into());
    app.refresh_projection();
    publish_focus_doc(&mut app, Value::Null, 1);

    app.keyboard_locked = true;
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-locked", "target": {"terminal": "t2"}}),
        2,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));
    app.keyboard_locked = false;

    // Unlocking must not replay the dropped request.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-locked", "target": {"terminal": "t2"}}),
        2,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));

    app.mode = Mode::Copy;
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-copy", "target": {"terminal": "t2"}}),
        3,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));
    app.mode = Mode::Normal;

    app.help = true;
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-help", "target": {"terminal": "t2"}}),
        4,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));
    app.help = false;

    // Fetch errors and invalid payloads are ignored.
    publish_focus_doc_state(
        &mut app,
        json!({"schema": 1, "id": "req-err", "target": {"terminal": "t2"}}),
        5,
        true,
        false,
        Some("timeout"),
    );
    publish_focus_doc(
        &mut app,
        json!({"schema": 2, "id": "req-bad-schema", "target": {"terminal": "t2"}}),
        6,
    );
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "  ", "target": {"terminal": "t2"}}),
        7,
    );
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-tab-only", "target": {"tab": "tab"}}),
        8,
    );
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-two-kinds", "target": {"terminal": "t2", "space": "docs"}}),
        9,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));
}

#[tokio::test]
async fn focus_request_supports_remote_terminal_space_tab_and_multi_endpoint_index() {
    let mut app = app_with_spaces(&[("t1", "acme-shop")]);
    pending(&mut app);
    app.focused = Some("t1".into());

    let mut remote_t7 = crate::sidebar::fixture::term("host-b/t7");
    remote_t7.cwd = "/home/user/remote-repo".into();
    remote_t7.argv = vec!["claude".into()];
    remote_t7.status = Some(serde_json::from_value(json!({"state": "idle"})).unwrap());
    remote_t7.labels.insert("herdr.space".into(), "sp-b".into());
    remote_t7.labels.insert("herdr.tab".into(), "tb-b".into());

    let mut terms = app
        .view
        .inventory
        .terminals()
        .values()
        .cloned()
        .collect::<Vec<_>>();
    for t in &mut terms {
        t.argv = vec!["claude".into()];
        t.status = Some(serde_json::from_value(json!({"state": "idle"})).unwrap());
    }
    terms.push(remote_t7);
    let machine: hc_proto::machine::MachineView = serde_json::from_value(json!({
        "name": "host-b",
        "target": "host-b",
        "id": "id-host-b",
        "host": "host-b",
        "version": "0.1.23",
        "state": "connected"
    }))
    .unwrap();
    app.view.machines = Some(vec![machine]);
    app.view.inventory_mut().replace(2, terms);
    app.refresh_projection();
    publish_focus_doc(&mut app, Value::Null, 1);

    // Conflicting machine + full address is ignored.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-mismatch", "machine": "host-a", "target": {"terminal": "host-b/t7"}}),
        2,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));

    // Bare terminal + machine (inside target) focuses remote terminal.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-remote-bare", "target": {"machine": "host-b", "terminal": "t7"}}),
        3,
    );
    assert_eq!(app.focused.as_deref(), Some("host-b/t7"));

    // Full address focuses back to t1 (and full remote address works too).
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-local", "target": {"terminal": "t1"}}),
        4,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));

    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-remote-full", "target": {"terminal": "host-b/t7"}}),
        5,
    );
    assert_eq!(app.focused.as_deref(), Some("host-b/t7"));

    // Local space switches back, then multi-endpoint 1-based index 2 selects host-b/t7.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-local-space", "target": {"space": "acme-shop"}}),
        6,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));

    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-multi-idx", "target": {"index": 2}}),
        7,
    );
    assert_eq!(app.focused.as_deref(), Some("host-b/t7"));

    // Remote space and tab by name, with the machine inside `target`.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-back", "target": {"terminal": "t1"}}),
        8,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-remote-space-tab",
               "target": {"machine": "host-b", "space": "sp-b", "tab": "tb-b"}}),
        9,
    );
    assert_eq!(app.focused.as_deref(), Some("host-b/t7"));

    // An index never takes a machine, inside or outside `target`.
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-back-2", "target": {"terminal": "t1"}}),
        10,
    );
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-idx-machine", "target": {"machine": "host-b", "index": 2}}),
        11,
    );
    publish_focus_doc(
        &mut app,
        json!({"schema": 1, "id": "req-idx-top-machine", "machine": "host-b", "target": {"index": 2}}),
        12,
    );
    assert_eq!(app.focused.as_deref(), Some("t1"));
}
