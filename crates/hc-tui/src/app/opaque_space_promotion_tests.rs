use std::sync::Arc;

use hc_proto::terminal::Terminal;
use hc_proto::watch::{DocKey, Document, View, Watcher};
use serde_json::json;
use tokio::sync::mpsc;

use super::{App, OpenAttach, Probe};
use crate::sidebar::fixture::{machine, term};

const OPAQUE_SPACE: &str = "0123456789abcdef0123456789abcdef";

fn test_app(terms: Vec<Terminal>, remote: Option<&str>, app_doc: Option<serde_json::Value>) -> App {
    let (accepted, _rx) = mpsc::channel(1);
    let (rpc, sub) = crate::testcore::openers(accepted);
    let watcher = Watcher::with_openers(
        rpc,
        sub,
        hc_proto::watch::WatchParams {
            traversal: Some(crate::project::agent_traversal),
            ..hc_proto::watch::WatchParams::default()
        },
    );
    let open: OpenAttach = Arc::new(|_| unreachable!("no attach in this test"));
    let config = crate::config::Config::default();
    let live = config.live_keybinds();
    let shell = crate::chrome::ClientShellConfig::from_config(
        &config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    let mut app = App::new(watcher, open, live, shell, Arc::new(Probe::default()));
    let machines = remote
        .map(|name| vec![machine(name, "connected")])
        .unwrap_or_default();
    let mut view = View {
        link: hc_proto::watch::Link::Online,
        rpc: hc_proto::watch::Link::Online,
        core: Some(hc_proto::hello::CoreInfo {
            id: "id-host-a".into(),
            name: "host-a".into(),
            hostname: None,
        }),
        machines: Some(machines),
        ..Default::default()
    };
    view.inventory_mut().replace(1, terms);
    if let Some(value) = app_doc {
        view.documents_mut().insert(
            DocKey {
                machine: remote.map(str::to_owned),
                name: "herdr-app".into(),
            },
            Arc::new(Document {
                value,
                version: 1,
                ..Default::default()
            }),
        );
    }
    app.view = view;
    app
}

#[tokio::test]
async fn promotion_seeding_clears_unadopted_opaque_id() {
    let mut bare_opaque = term("host-b/t1");
    bare_opaque.cwd = "/home/user/acme-shop".into();
    bare_opaque
        .labels
        .insert("herdr.space".into(), OPAQUE_SPACE.into());
    let mut app = test_app(vec![bare_opaque], Some("host-b"), None);
    app.focused = Some("host-b/t1".into());
    app.refresh_projection();
    let proposal = app
        .creation(Some(true), false)
        .unwrap()
        .promotion
        .expect("missing herdr.tab triggers promotion")
        .proposal;
    assert!(!proposal.custom_label);
    assert_eq!(proposal.name, "");
}

#[tokio::test]
async fn promotion_seeding_preserves_custom_opaque_and_normal_names() {
    let custom_opaque_doc = json!({
        "spaces": [{
            "id": "s1",
            "name": OPAQUE_SPACE,
            "folder": "/home/user/acme-shop",
            "tabs": [{"id": "tab1", "root": {"type": "block", "content": {"terminal": "t1"}}}]
        }]
    });
    let mut app_term = term("t1");
    app_term.cwd = "/home/user/acme-shop".into();
    let mut app = test_app(vec![app_term], None, Some(custom_opaque_doc));
    app.focused = Some("t1".into());
    app.refresh_projection();
    let proposal = app
        .creation(Some(true), false)
        .unwrap()
        .promotion
        .expect("unlabeled app space member triggers promotion")
        .proposal;
    assert!(proposal.custom_label);
    assert_eq!(proposal.name, OPAQUE_SPACE);

    let mut folder_term = term("t1");
    folder_term.cwd = "/home/user/acme-shop".into();
    let mut app = test_app(vec![folder_term], None, None);
    app.focused = Some("t1".into());
    app.refresh_projection();
    let proposal = app
        .creation(Some(true), false)
        .unwrap()
        .promotion
        .expect("folder space triggers promotion")
        .proposal;
    assert!(!proposal.custom_label);
    assert_eq!(proposal.name, "acme-shop");

    let mut custom_term = term("t1");
    custom_term.cwd = "/home/user/acme-shop".into();
    custom_term
        .labels
        .insert("herdr.space".into(), "core-api".into());
    let mut app = test_app(vec![custom_term], None, None);
    app.focused = Some("t1".into());
    app.refresh_projection();
    let proposal = app
        .creation(Some(true), false)
        .unwrap()
        .promotion
        .expect("custom space missing herdr.tab triggers promotion")
        .proposal;
    assert!(proposal.custom_label);
    assert_eq!(proposal.name, "core-api");
}
