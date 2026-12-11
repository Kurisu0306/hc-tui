//! The client-side repository probe end to end: one `machine.exec` per
//! directory, facts written on records that carry none, and the sidebar
//! projection reading them like origin facts.
use super::waiting::{METHODS, exec_result, publish, serve_all, waiting_app};
use super::*;
use crate::app::git_probe::Outcome;
use crate::testcore;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

const ACME: &str = "gitdir=/src/acme/.git\ncommon=/src/acme/.git\ntop=/src/acme\nbare=false\nbranch=main\nab=2\t1\n";

fn shell(address: &str, cwd: &str) -> hc_proto::terminal::Terminal {
    let mut term = crate::sidebar::fixture::term(address);
    term.cwd = cwd.into();
    term.labels.insert("herdr.space".into(), "space-a".into());
    term.labels
        .insert("herdr.tab".into(), format!("tab-{address}"));
    term
}

async fn git_result(app: &mut App) -> Outcome {
    tokio::time::timeout(testcore::DEADLINE, app.git.rx.recv())
        .await
        .expect("probe never resolved")
        .expect("probe worker stopped")
}

fn not_a_repository() -> Value {
    json!({
        "code": 3, "signal": null, "stdout": "", "stderr": "",
        "truncated": false, "timed_out": false, "ms": 1,
    })
}

#[tokio::test]
async fn a_probed_repository_shows_its_branch_and_divergence() {
    let (mut app, rpc_rx) = waiting_app();
    app.set_git_probe(true);
    let (requests, mut recorded) = mpsc::channel(64);
    let answers = Arc::new(|req: &Value| {
        assert_eq!(req["method"], "machine.exec");
        exec_result(ACME)
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![shell("t1", "/src/acme/web")]);
    let workspace = &app.projection.snapshot.workspaces[0];
    assert_eq!(workspace.branch, None, "nothing is shown before the answer");

    let outcome = git_result(&mut app).await;
    app.on_git_result(outcome);
    let workspace = &app.projection.snapshot.workspaces[0];
    assert_eq!(workspace.branch.as_deref(), Some("main"));
    assert_eq!(workspace.git_ahead_behind, Some((2, 1)));

    // The probe ran in the terminal's directory, on the local machine.
    let request = loop {
        let request = recorded.recv().await.unwrap();
        if request["method"] == "machine.exec" {
            break request;
        }
    };
    assert_eq!(request["params"]["cwd"], "/src/acme/web");
    assert_eq!(request["params"]["on"], Value::Null);
    assert_eq!(request["params"]["env"]["GIT_OPTIONAL_LOCKS"], "0");

    // An unchanged publish keeps the facts without asking again.
    let facts = app.view.inventory.get("t1").unwrap().repository.clone();
    assert_eq!(facts.as_ref().unwrap().core_id, "id-host-a");
    publish(&mut app, vec![shell("t1", "/src/acme/web")]);
    assert_eq!(app.view.inventory.get("t1").unwrap().repository, facts);
    serve.abort();
}

#[tokio::test]
async fn terminals_in_one_directory_share_one_probe_and_a_plain_directory_stays_blank() {
    let (mut app, rpc_rx) = waiting_app();
    app.set_git_probe(true);
    let (requests, mut recorded) = mpsc::channel(64);
    let answers = Arc::new(|req: &Value| {
        if req["params"]["cwd"] == "/src/acme" {
            exec_result(ACME)
        } else {
            not_a_repository()
        }
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(
        &mut app,
        vec![
            shell("t1", "/src/acme"),
            shell("t2", "/src/acme"),
            shell("t3", "/tmp/scratch"),
        ],
    );
    for _ in 0..2 {
        let outcome = git_result(&mut app).await;
        app.on_git_result(outcome);
    }
    assert!(app.view.inventory.get("t1").unwrap().repository.is_some());
    assert!(app.view.inventory.get("t2").unwrap().repository.is_some());
    assert_eq!(app.view.inventory.get("t3").unwrap().repository, None);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let mut execs = 0;
    while let Ok(request) = recorded.try_recv() {
        execs += usize::from(request["method"] == "machine.exec");
    }
    assert_eq!(execs, 2, "one probe per directory, not per terminal");
    serve.abort();
}

#[tokio::test]
async fn origin_facts_are_never_probed_or_replaced() {
    let (mut app, mut rpc_rx) = waiting_app();
    app.set_git_probe(true);
    let mut described = shell("t1", "/src/acme");
    described.repository = crate::git_probe::parse(ACME, "origin-core", "/src/acme");
    publish(&mut app, vec![described.clone()]);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(rpc_rx.try_recv().is_err(), "a described record was probed");
    assert_eq!(
        app.view.inventory.get("t1").unwrap().repository,
        described.repository
    );
}

#[tokio::test]
async fn a_failed_probe_keeps_what_was_known() {
    let (mut app, rpc_rx) = waiting_app();
    app.set_git_probe(true);
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve_all(rpc_rx, requests, METHODS, Arc::new(|_| exec_result(ACME)));
    publish(&mut app, vec![shell("t1", "/src/acme")]);
    let outcome = git_result(&mut app).await;
    let key = outcome.key.clone();
    app.on_git_result(outcome);
    assert!(app.view.inventory.get("t1").unwrap().repository.is_some());
    app.on_git_result(Outcome {
        key,
        found: crate::app::git_probe::Found::Failed,
    });
    assert!(app.view.inventory.get("t1").unwrap().repository.is_some());
    serve.abort();
}
