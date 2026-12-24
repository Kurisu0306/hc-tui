//! A reconnect to the same core keeps the last applied focus request id.

use super::focus_request::{pending, publish_focus_doc, publish_focus_doc_state};
use super::*;
use serde_json::{Value, json};

fn core(id: &str) -> Option<hc_proto::hello::CoreInfo> {
    Some(hc_proto::hello::CoreInfo {
        id: id.into(),
        name: "core".into(),
        hostname: None,
    })
}

fn request_t2(id: &str) -> Value {
    json!({"schema": 1, "id": id, "target": {"terminal": "t2"}})
}

#[tokio::test]
async fn a_same_core_reconnect_keeps_the_last_applied_id() {
    let mut app = app_with_spaces(&[("t1", "acme-shop"), ("t2", "docs")]);
    pending(&mut app);
    app.view.core = core("id-local");
    app.focused = Some("t1".into());
    app.refresh_projection();
    publish_focus_doc(&mut app, Value::Null, 1);
    publish_focus_doc(&mut app, request_t2("req-1"), 2);
    assert_eq!(app.focused.as_deref(), Some("t2"));
    app.focused = Some("t1".into());
    app.refresh_projection();

    // Reconnect: a fresh hello from the same core, the document refetching,
    // then the refetched copy of the request already applied.
    app.view.core = core("id-local");
    publish_focus_doc_state(&mut app, request_t2("req-1"), 2, true, true, None);
    publish_focus_doc(&mut app, request_t2("req-1"), 2);
    assert_eq!(
        app.focused.as_deref(),
        Some("t1"),
        "no replay after reconnect"
    );
    assert_eq!(app.last_applied_focus_id.as_deref(), Some("req-1"));

    // A request written while disconnected is new, so it applies once read.
    publish_focus_doc(&mut app, request_t2("req-2"), 3);
    assert_eq!(app.focused.as_deref(), Some("t2"));
}
