//! Watcher machine-list-only refresh (`Watcher::refresh_machines`) tests:
//! immediate refresh without heartbeat or `doc.get` churn, coalescing behind an
//! in-flight `machine.list`, and no-op behavior when `machine.list` is unsupported.

mod common;

use common::attach::DEADLINE;
use common::fakecore::hello_result_framed;
use common::minimal_terminal;
use common::watcher::{METHODS, await_view, serve_rpc, serve_subscribe, spawn_fake, watcher};
use hc_proto::watch::Link;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};
use tokio::time::timeout;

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

#[tokio::test]
async fn refresh_machines_triggers_immediate_machine_list_without_heartbeat_or_doc_refetch() {
    let (watcher, accepted) = watcher(vec!["hc-tui".into()]);
    let sub_online = Arc::new(Notify::new());
    let connected = Arc::new(AtomicBool::new(false));
    let list_calls = Arc::new(AtomicUsize::new(0));
    let doc_calls = Arc::new(AtomicUsize::new(0));

    let fake = {
        let sub_online = Arc::clone(&sub_online);
        let connected = Arc::clone(&connected);
        let list_calls = Arc::clone(&list_calls);
        let doc_calls = Arc::clone(&doc_calls);
        spawn_fake(accepted, move |core, framed| {
            let sub_online = Arc::clone(&sub_online);
            let connected = Arc::clone(&connected);
            let list_calls = Arc::clone(&list_calls);
            let doc_calls = Arc::clone(&doc_calls);
            Box::pin(async move {
                if framed {
                    // Wait until `install_sub` finishes so startup runs one
                    // deterministic initial `machine.list` and `doc.get` pass.
                    sub_online.notified().await;
                    serve_rpc(core, METHODS, move |req| match req["method"].as_str() {
                        Some("machine.list") => {
                            list_calls.fetch_add(1, Ordering::SeqCst);
                            let state = if connected.load(Ordering::SeqCst) {
                                "connected"
                            } else {
                                "unreachable"
                            };
                            Some(Ok(json!({"machines": [machine_entry("host-b", state)]})))
                        }
                        Some("doc.get") => {
                            doc_calls.fetch_add(1, Ordering::SeqCst);
                            Some(Ok(json!({"value": null, "version": 1})))
                        }
                        _ => Some(Ok(Value::Null)),
                    })
                    .await;
                } else {
                    let mut core = core;
                    serve_subscribe(&mut core, METHODS, json!({"seq": 1, "terminals": []})).await;
                    // Hold subscription silent: zero heartbeats, zero terminal events.
                    std::future::pending::<()>().await;
                }
            })
        })
    };

    await_view(&watcher, |v| matches!(v.link, Link::Online)).await;
    sub_online.notify_one();

    await_view(&watcher, |v| {
        matches!(v.rpc, Link::Online)
            && v.machines
                .as_ref()
                .is_some_and(|m| m.len() == 1 && m[0].state == "unreachable")
            && v.documents.len() == 2
            && v.documents.values().all(|d| !d.fetching)
    })
    .await;

    assert_eq!(list_calls.load(Ordering::SeqCst), 1);
    let doc_gets_before = doc_calls.load(Ordering::SeqCst);
    assert_eq!(doc_gets_before, 2);

    connected.store(true, Ordering::SeqCst);
    watcher.refresh_machines();

    let updated = await_view(&watcher, |v| {
        v.machines
            .as_ref()
            .is_some_and(|m| m.len() == 1 && m[0].state == "connected")
    })
    .await;
    assert_eq!(updated.machines.as_ref().unwrap()[0].state, "connected");
    // Allow any stray follow-up fetches time to appear if queued by mistake.
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(list_calls.load(Ordering::SeqCst), 2);
    assert_eq!(doc_calls.load(Ordering::SeqCst), doc_gets_before);

    watcher.stop();
    fake.abort();
}

#[tokio::test]
async fn refresh_machines_while_machine_list_in_flight_queues_followup_fetch() {
    let (watcher, accepted) = watcher(vec![]);
    let sub_online = Arc::new(Notify::new());
    let list_calls = Arc::new(AtomicUsize::new(0));
    let (held_tx, mut held_rx) = mpsc::channel::<Value>(4);
    let (reply_tx, reply_rx) = mpsc::channel::<(Value, Value)>(4);
    let mut reply_rx = Some(reply_rx);

    let fake = {
        let sub_online = Arc::clone(&sub_online);
        let list_calls = Arc::clone(&list_calls);
        spawn_fake(accepted, move |mut core, framed| {
            let sub_online = Arc::clone(&sub_online);
            let list_calls = Arc::clone(&list_calls);
            let held_tx = held_tx.clone();
            let reply_rx = if framed { reply_rx.take() } else { None };
            Box::pin(async move {
                if framed {
                    sub_online.notified().await;
                    core.answer_hello(hello_result_framed(METHODS, &[], true))
                        .await;
                    let mut reply_rx = reply_rx.expect("one rpc conn");
                    loop {
                        tokio::select! {
                            req = core.try_read_request() => match req {
                                Some(req) => match req["method"].as_str() {
                                    Some("machine.list") => {
                                        let call = list_calls.fetch_add(1, Ordering::SeqCst) + 1;
                                        if call == 1 {
                                            held_tx.send(req["id"].clone()).await.unwrap();
                                        } else {
                                            core.reply(
                                                &req["id"],
                                                json!({"machines": [machine_entry("host-b", "connected")]}),
                                            )
                                            .await;
                                        }
                                    }
                                    _ => core.reply(&req["id"], Value::Null).await,
                                },
                                None => break,
                            },
                            Some((id, result)) = reply_rx.recv() => {
                                core.reply(&id, result).await;
                            }
                        }
                    }
                } else {
                    serve_subscribe(&mut core, METHODS, json!({"seq": 1, "terminals": []})).await;
                    std::future::pending::<()>().await;
                }
            })
        })
    };

    await_view(&watcher, |v| matches!(v.link, Link::Online)).await;
    sub_online.notify_one();

    // Wait until pre-connect `machine.list` #1 is in flight on the wire.
    let first_id = timeout(DEADLINE, held_rx.recv())
        .await
        .expect("initial machine.list never sent")
        .unwrap();

    // Queue `refresh_machines` while fetch #1 is still in flight; verify no
    // concurrent second fetch spawns until fetch #1 resolves.
    watcher.refresh_machines();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(list_calls.load(Ordering::SeqCst), 1);

    // Resolve fetch #1 with stale `unreachable`, then verify the queued follow-up lands.
    reply_tx
        .send((
            first_id,
            json!({"machines": [machine_entry("host-b", "unreachable")]}),
        ))
        .await
        .unwrap();

    let updated = await_view(&watcher, |v| {
        v.machines
            .as_ref()
            .is_some_and(|m| m.len() == 1 && m[0].state == "connected")
    })
    .await;
    assert_eq!(updated.machines.as_ref().unwrap()[0].state, "connected");
    assert_eq!(list_calls.load(Ordering::SeqCst), 2);

    watcher.stop();
    fake.abort();
}

#[tokio::test]
async fn refresh_machines_is_noop_when_machines_feature_is_disabled() {
    const NO_MACHINE_LIST: &[&str] = &["hello", "terminal.list", "doc.get", "events.subscribe"];

    let (watcher, accepted) = watcher(vec![]);
    let sub_online = Arc::new(Notify::new());
    let list_calls = Arc::new(AtomicUsize::new(0));
    let (events_tx, events_rx) = mpsc::channel::<(String, Value)>(8);
    let mut events_rx = Some(events_rx);

    let fake = {
        let sub_online = Arc::clone(&sub_online);
        let list_calls = Arc::clone(&list_calls);
        spawn_fake(accepted, move |mut core, framed| {
            let sub_online = Arc::clone(&sub_online);
            let list_calls = Arc::clone(&list_calls);
            let events_rx = if framed { None } else { events_rx.take() };
            Box::pin(async move {
                if framed {
                    sub_online.notified().await;
                    serve_rpc(core, NO_MACHINE_LIST, move |req| {
                        if req["method"] == "machine.list" {
                            list_calls.fetch_add(1, Ordering::SeqCst);
                        }
                        Some(Ok(Value::Null))
                    })
                    .await;
                } else {
                    let mut t7 = minimal_terminal();
                    t7["address"] = json!("t7");
                    serve_subscribe(
                        &mut core,
                        NO_MACHINE_LIST,
                        json!({"seq": 1, "terminals": [t7]}),
                    )
                    .await;
                    let mut events_rx = events_rx.expect("one sub conn");
                    while let Some((method, params)) = events_rx.recv().await {
                        core.notify(&method, params).await;
                    }
                }
            })
        })
    };

    await_view(&watcher, |v| matches!(v.link, Link::Online)).await;
    sub_online.notify_one();

    await_view(&watcher, |v| {
        matches!(v.rpc, Link::Online) && v.notes.contains_key("machine.list")
    })
    .await;
    assert_eq!(list_calls.load(Ordering::SeqCst), 0);

    watcher.refresh_machines();

    // Drive an unrelated title event through `Actor::run` after `refresh_machines`
    // so the actor drains `commands` and pumps without issuing `machine.list`.
    events_tx
        .send((
            "event".into(),
            json!({"seq": 2, "type": "title", "terminal": "t7", "data": {"title": "after"}}),
        ))
        .await
        .unwrap();
    let settled = await_view(&watcher, |v| {
        v.inventory.get("t7").is_some_and(|t| t.title == "after")
    })
    .await;
    assert!(settled.machines.is_none() && settled.machines_unsupported);
    assert!(settled.notes.contains_key("machine.list"));
    assert_eq!(list_calls.load(Ordering::SeqCst), 0);

    watcher.stop();
    fake.abort();
}

/// A `machine.list` that fails leaves a note too, but the core has the method:
/// its machines are unknown, not absent.
#[tokio::test]
async fn a_failed_machine_list_is_not_an_unsupported_one() {
    let (watcher, accepted) = watcher(vec![]);
    let fake = spawn_fake(accepted, move |mut core, framed| {
        Box::pin(async move {
            if framed {
                serve_rpc(core, METHODS, |req| match req["method"].as_str() {
                    Some("machine.list") => Some(Err(("busy".into(), "try again".into()))),
                    _ => Some(Ok(Value::Null)),
                })
                .await;
            } else {
                serve_subscribe(&mut core, METHODS, json!({"seq": 1, "terminals": []})).await;
                std::future::pending::<()>().await;
            }
        })
    });
    let view = await_view(&watcher, |v| v.notes.contains_key("machine.list")).await;
    assert!(view.machines.is_none() && !view.machines_unsupported);

    watcher.stop();
    fake.abort();
}
