use super::super::*;
use crate::chrome::snapshot::{ClientEndpointId, ClientEndpointStatus};
use crate::operations::{Action, MachineOp, Outcome};
use crate::testcore::{self, FakeCore};
use hc_proto::frame::{Frame, Kind};
use hc_proto::watch::{Link, WatchParams};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

fn machine_entry(name: &str, state: &str) -> Value {
    json!({
        "name": name,
        "target": name,
        "id": format!("core-{name}"),
        "host": name,
        "version": "0.0",
        "state": state,
    })
}

struct Harness {
    app: App,
    list_calls: Arc<AtomicUsize>,
    doc_calls: Arc<AtomicUsize>,
    events_tx: mpsc::Sender<(String, Value)>,
}

async fn setup_harness(documents: Vec<String>, connect_fails: bool) -> Harness {
    let expected_docs = documents.len() * 2;
    let (rpc_accepted, mut rpc_rx) = mpsc::channel(8);
    let rpc = testcore::shared_rpc_opener(rpc_accepted);
    let (sub_accepted, mut sub_rx) = mpsc::channel(4);
    let (_, sub) = testcore::openers(sub_accepted);
    let watcher = Watcher::with_openers(
        rpc.clone(),
        sub,
        WatchParams {
            documents,
            traversal: Some(crate::project::agent_traversal),
            ..WatchParams::default()
        },
    );
    let open: OpenAttach = Arc::new(|_| Box::pin(std::future::pending()));
    let config = crate::config::Config::default();
    let live = config.live_keybinds();
    let shell = crate::chrome::ClientShellConfig::from_config(
        &config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    let mut app = App::new(watcher, open, live, shell, Arc::new(Probe::default()));
    app.set_operations(rpc);

    let (events_tx, mut events_rx) = mpsc::channel::<(String, Value)>(8);
    let _sub_server = tokio::spawn(async move {
        let mut core = sub_rx.recv().await.unwrap();
        core.read_hello().await;
        let mut t7 = testcore::minimal_terminal();
        t7["address"] = json!("t7");
        testcore::serve_subscribe(&mut core, json!({"seq": 1, "terminals": [t7]})).await;
        while let Some((method, params)) = events_rx.recv().await {
            core.notify(&method, params).await;
        }
    });

    let connected = Arc::new(AtomicBool::new(false));
    let list_calls = Arc::new(AtomicUsize::new(0));
    let doc_calls = Arc::new(AtomicUsize::new(0));
    let sub_online = Arc::new(Notify::new());
    let connected_srv = Arc::clone(&connected);
    let list_calls_srv = Arc::clone(&list_calls);
    let doc_calls_srv = Arc::clone(&doc_calls);
    let sub_online_srv = Arc::clone(&sub_online);

    let _rpc_server = tokio::spawn(async move {
        let mut core: FakeCore = rpc_rx.recv().await.unwrap();
        core.read_hello().await;
        // Wait until `install_sub` finishes so startup runs one deterministic pass.
        sub_online_srv.notified().await;
        core.answer_hello(
            true,
            &[
                "doc.get",
                "doc.set",
                "machine.list",
                "machine.connect",
                "terminal.list",
                "terminal.run",
            ],
            &[],
        )
        .await;
        while let Some(frame) = core.try_read_frame().await {
            if frame.channel != 0 || frame.kind != Kind::Data {
                continue;
            }
            let req: Value = serde_json::from_slice(&frame.payload).unwrap();
            if req["method"] == "machine.connect" && connect_fails {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": req["id"],
                    "error": {
                        "code": -32000,
                        "message": "ssh unreachable",
                        "data": {"kind": "failed", "hint": "ssh unreachable"}
                    }
                });
                core.send(&Frame::data(0, serde_json::to_vec(&err).unwrap()).encode())
                    .await;
                continue;
            }
            let result = match req["method"].as_str() {
                Some("doc.get") => {
                    doc_calls_srv.fetch_add(1, Ordering::SeqCst);
                    json!({"value": null, "version": 1})
                }
                Some("machine.list") => {
                    list_calls_srv.fetch_add(1, Ordering::SeqCst);
                    let state = if connected_srv.load(Ordering::SeqCst) {
                        "connected"
                    } else {
                        "unreachable"
                    };
                    json!({"machines": [machine_entry("host-b", state)]})
                }
                Some("machine.connect") => {
                    assert_eq!(req["params"], json!({"machine": "host-b"}));
                    connected_srv.store(true, Ordering::SeqCst);
                    json!({})
                }
                // The login terminal. Its `hc machine login` connects.
                Some("terminal.run") => {
                    connected_srv.store(true, Ordering::SeqCst);
                    let mut term = testcore::minimal_terminal();
                    term["address"] = json!("t9");
                    term["created_ms"] = json!(9);
                    term
                }
                Some("terminal.list") => json!({"terminals": []}),
                _ => json!({}),
            };
            core.reply(&req["id"], result).await;
        }
    });

    testcore::await_view(&app.watcher, |v| matches!(v.link, Link::Online)).await;
    sub_online.notify_one();

    testcore::await_view(&app.watcher, |v| {
        matches!(v.link, Link::Online)
            && matches!(v.rpc, Link::Online)
            && v.core.as_ref().is_some_and(|c| c.id == "core-fake-1")
            && v.machines
                .as_ref()
                .is_some_and(|m| m.len() == 1 && m[0].state == "unreachable")
            && v.documents.len() == expected_docs
            && v.documents
                .values()
                .all(|d| !d.fetching && d.error.is_none())
    })
    .await;
    app.on_view();
    assert_eq!(
        endpoint_status(&app, "host-b"),
        ClientEndpointStatus::Attention
    );
    assert_eq!(list_calls.load(Ordering::SeqCst), 1);

    Harness {
        app,
        list_calls,
        doc_calls,
        events_tx,
    }
}

fn endpoint_status(app: &App, machine: &str) -> ClientEndpointStatus {
    app.projection
        .endpoints
        .iter()
        .find(|e| e.endpoint_id == ClientEndpointId::Remote(machine.into()))
        .expect("remote endpoint missing")
        .status
}

async fn pump_title_barrier(harness: &mut Harness) {
    harness
        .events_tx
        .send((
            "event".into(),
            json!({"seq": 2, "type": "title", "terminal": "t7", "data": {"title": "barrier"}}),
        ))
        .await
        .unwrap();
    tokio::time::timeout(testcore::DEADLINE, async {
        loop {
            harness.app.watcher.changed_since(harness.app.seen).await;
            harness.app.on_view();
            if harness
                .app
                .view
                .inventory
                .get("t7")
                .is_some_and(|t| t.title == "barrier")
            {
                return;
            }
        }
    })
    .await
    .expect("title barrier never reached app");
    tokio::time::sleep(Duration::from_millis(50)).await;
}

#[tokio::test]
async fn machine_connect_success_refreshes_machines_and_updates_sidebar_endpoint_status() {
    let mut harness = setup_harness(vec!["hc-tui".into()], false).await;
    let doc_gets_before = harness.doc_calls.load(Ordering::SeqCst);

    harness
        .app
        .submit_action(Action::Machine(MachineOp::Connect {
            machine: "host-b".into(),
        }));
    let result = tokio::time::timeout(
        testcore::DEADLINE,
        App::operation_result(&mut harness.app.operations),
    )
    .await
    .expect("machine.connect operation never settled");
    assert!(
        matches!(
            &result,
            Some(Ok(Outcome::MachineConnected { core })) if core == "core-fake-1"
        ),
        "unexpected machine.connect outcome"
    );
    harness.app.on_operation(result);

    tokio::time::timeout(testcore::DEADLINE, async {
        loop {
            harness.app.watcher.changed_since(harness.app.seen).await;
            harness.app.on_view();
            if endpoint_status(&harness.app, "host-b") == ClientEndpointStatus::Online {
                return;
            }
        }
    })
    .await
    .expect(
        "expected immediate machine.list refresh updating host-b sidebar endpoint status to Online",
    );

    assert_eq!(harness.list_calls.load(Ordering::SeqCst), 2);
    assert_eq!(harness.doc_calls.load(Ordering::SeqCst), doc_gets_before);
}

#[tokio::test]
async fn machine_connect_failure_surfaces_notice_and_does_not_refresh_machines() {
    let mut harness = setup_harness(vec![], true).await;

    harness
        .app
        .submit_action(Action::Machine(MachineOp::Connect {
            machine: "host-b".into(),
        }));
    let result = tokio::time::timeout(
        testcore::DEADLINE,
        App::operation_result(&mut harness.app.operations),
    )
    .await
    .expect("machine.connect error never settled");
    assert!(matches!(&result, Some(Err(_))));
    harness.app.on_operation(result);

    assert!(
        harness
            .app
            .notice
            .as_ref()
            .is_some_and(|n| n.title == "Action failed" && !n.body.is_empty()),
        "expected Action failed notice on connect error"
    );

    pump_title_barrier(&mut harness).await;
    assert_eq!(harness.list_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        endpoint_status(&harness.app, "host-b"),
        ClientEndpointStatus::Attention
    );
}

#[tokio::test]
async fn stale_machine_connected_for_different_core_does_not_refresh_machines() {
    let mut harness = setup_harness(vec![], false).await;

    // A stale connect completion for another core id must be ignored by the
    // core-identity fence and never emit a refresh on the active core.
    harness.app.on_operation(Some(Ok(Outcome::MachineConnected {
        core: "other-core".into(),
    })));

    pump_title_barrier(&mut harness).await;
    assert_eq!(harness.list_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        endpoint_status(&harness.app, "host-b"),
        ClientEndpointStatus::Attention
    );
}

#[tokio::test]
async fn closing_the_login_terminal_refreshes_machines() {
    let mut harness = setup_harness(vec![], false).await;
    harness.app.log_in_or_connect("host-b".into());
    while harness.app.pending_actions > 0 {
        let outcome = App::operation_result(&mut harness.app.operations).await;
        harness.app.on_operation(outcome);
    }
    assert!(harness.app.popup.is_some(), "login terminal");

    harness.app.close_popup();
    testcore::await_view(&harness.app.watcher, |v| {
        v.machines
            .as_ref()
            .is_some_and(|m| m[0].state == "connected")
    })
    .await;
    assert_eq!(harness.list_calls.load(Ordering::SeqCst), 2);
}
