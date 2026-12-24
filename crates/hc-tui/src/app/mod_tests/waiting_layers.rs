//! The Waiting overlay's cadence and layers: the fast cadence for a
//! candidate, backoff, dropped stale results, the Claude `file.read`
//! layer on an idle word and an unoffered method. Helpers live in
//! `waiting`.
use super::waiting::{
    METHODS, agent_status_of, exec_result, is_listing, ps, publish, serve_all, waiting_agent,
    waiting_app, waiting_result,
};
use crate::chrome::status::AgentStatus;
use crate::waiting;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

#[tokio::test]
async fn leaving_eligibility_loses_the_sighting() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let answers = Arc::new(|_req: &Value| {
        exec_result(
            "  4242       1       08:20 devin\n\
                 4300    4242       07:00 sh -c sleep 30\n\
                 5200       1       08:30 devin\n\
                 5300    5200       07:10 sh -c sleep 10\n",
        )
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(
        &mut app,
        vec![
            waiting_agent("t1", "idle", "devin", 4242),
            waiting_agent("t2", "idle", "devin", 5200),
        ],
    );
    // Both sighted in the shared listing.
    let first = waiting_result(&mut app).await;
    let second = waiting_result(&mut app).await;
    app.on_waiting_result(first);
    app.on_waiting_result(second);

    // t1 turns working — not probeable — while t2's own cycle runs:
    // the sighting for t1 must go with its eligibility.
    publish(
        &mut app,
        vec![
            waiting_agent("t1", "working", "devin", 4242),
            waiting_agent("t2", "idle", "devin", 5200),
        ],
    );
    let probed = app.waiting["t2"].probed_at;
    app.tick_waiting(probed + std::time::Duration::from_secs(3));
    let _ = waiting_result(&mut app).await;

    // Back to idle, t1's next own listing is a fresh first sighting —
    // the stale one must not count it as the second.
    publish(
        &mut app,
        vec![
            waiting_agent("t1", "idle", "devin", 4242),
            waiting_agent("t2", "idle", "devin", 5200),
        ],
    );
    let outcome = waiting_result(&mut app).await;
    assert_eq!(outcome.address, "t1");
    assert!(outcome.candidate && !outcome.waiting);
    serve.abort();
}

#[tokio::test]
async fn a_candidate_shell_keeps_the_fast_cadence() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let answers = Arc::new(|_req: &Value| {
        exec_result(&ps(
            4242,
            "08:20",
            "  4300    4242       07:00 sh -c sleep 30\n",
        ))
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![waiting_agent("t1", "idle", "devin", 4242)]);

    // A candidate keeps ~3s so the second sighting shows quickly.
    let first = waiting_result(&mut app).await;
    assert!(first.candidate);
    app.on_waiting_result(first);
    let probed = app.waiting["t1"].probed_at;
    assert_eq!(
        app.waiting_due,
        Some(probed + std::time::Duration::from_secs(3))
    );

    // A Waiting verdict also stays fast so it clears quickly.
    app.tick_waiting(probed + std::time::Duration::from_secs(3));
    let second = waiting_result(&mut app).await;
    assert!(second.waiting);
    app.on_waiting_result(second);
    let probed = app.waiting["t1"].probed_at;
    assert_eq!(
        app.waiting_due,
        Some(probed + std::time::Duration::from_secs(3))
    );
    serve.abort();
}

#[tokio::test]
async fn an_empty_listing_backs_off_the_next_probe() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let answers = Arc::new(|_req: &Value| exec_result(&ps(4242, "08:20", "")));
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![waiting_agent("t1", "idle", "devin", 4242)]);

    // The listing found nothing: the next probe is ~10s out, not ~3s.
    let outcome = waiting_result(&mut app).await;
    assert!(!outcome.waiting && !outcome.candidate);
    app.on_waiting_result(outcome);
    let probed = app.waiting["t1"].probed_at;
    assert_eq!(
        app.waiting_due,
        Some(probed + std::time::Duration::from_secs(10))
    );

    // Nothing queues inside the backed-off window.
    app.tick_waiting(probed + std::time::Duration::from_secs(4));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let execs = std::iter::from_fn(|| recorded.try_recv().ok())
        .filter(is_listing)
        .count();
    assert_eq!(execs, 1, "a probe ran inside the backed-off window");
    serve.abort();
}

#[tokio::test]
async fn an_eligible_terminal_reprobes_on_the_cadence() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    // A persistent shell keeps the terminal on the fast ~3s cadence.
    let answers = Arc::new(|_req: &Value| {
        exec_result(&ps(
            4242,
            "08:20",
            "  4300    4242       07:00 sh -c sleep 30\n",
        ))
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![waiting_agent("t1", "idle", "devin", 4242)]);
    // A probe ran at eligibility and armed the cadence deadline.
    let first = waiting_result(&mut app).await;
    app.on_waiting_result(first);
    assert!(app.wake_deadline().is_some(), "no re-probe deadline armed");

    // Inside the window a tick queues nothing; at it, one new cycle.
    let probed = app.waiting["t1"].probed_at;
    app.tick_waiting(probed + std::time::Duration::from_secs(1));
    app.tick_waiting(probed + std::time::Duration::from_secs(3));
    let _ = waiting_result(&mut app).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let execs = recorded
        .try_recv()
        .into_iter()
        .chain(std::iter::from_fn(|| recorded.try_recv().ok()))
        .filter(is_listing)
        .count();
    assert_eq!(execs, 2, "expected one exec per ~3s cycle");
    serve.abort();
}

#[tokio::test]
async fn a_result_is_dropped_when_the_terminal_turns_working() {
    let (mut app, _rpc_rx) = waiting_app();
    // Seed a waiting verdict directly — the probe path is covered by
    // the listing test above; this one pins the drop rule.
    let term = waiting_agent("t1", "idle", "devin", 4242);
    publish(&mut app, vec![term.clone()]);
    app.on_waiting_result(crate::app::waiting::Outcome {
        address: "t1".into(),
        fingerprint: waiting::Fingerprint::of(&term).unwrap(),
        waiting: true,
        candidate: true,
    });
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);

    publish(
        &mut app,
        vec![waiting_agent("t1", "working", "devin", 4242)],
    );
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Working);
    assert!(
        app.waiting.is_empty(),
        "stale verdict survived the word change"
    );
}

#[tokio::test]
async fn an_unseen_completion_stays_done_then_shows_waiting() {
    let (mut app, _rpc_rx) = waiting_app();
    let mut term = waiting_agent("t1", "done", "devin", 4242);
    term.turn = 5;
    term.labels.insert("herdr.seen".into(), "0".into());
    publish(&mut app, vec![term.clone()]);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Done);
    app.on_waiting_result(crate::app::waiting::Outcome {
        address: "t1".into(),
        fingerprint: waiting::Fingerprint::of(&term).unwrap(),
        waiting: true,
        candidate: true,
    });
    // Unseen completion: the overlay never hides `Done`.
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Done);
    // Viewed: the completion acknowledges to Idle, and the overlay
    // presents Waiting while the background work runs.
    assert!(
        app.presentation
            .acknowledge(&mut app.projection, "t1", Some(true), &app.waiting)
    );
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
}

#[tokio::test]
async fn the_claude_sessions_file_drives_the_exact_layer() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let answers = Arc::new(|req: &Value| match req["method"].as_str() {
        Some("machine.exec") => {
            let argv = req["params"]["argv"].as_array().unwrap();
            if argv.iter().any(|a| a == "ps") {
                // The process layer finds nothing for Claude's pid.
                exec_result(&ps(4242, "08:20", ""))
            } else {
                exec_result("/home/user")
            }
        }
        Some("file.read") => {
            assert_eq!(
                req["params"]["path"],
                "/home/user/.claude/sessions/4242.json"
            );
            json!({
                "text": r#"{"pid":4242,"status":"shell","socket":"/private/sock"}"#,
                "first": 1, "last": 1, "lines": 1,
            })
        }
        _ => Value::Null,
    });
    let serve = serve_all(rpc_rx, requests, METHODS, answers);
    publish(
        &mut app,
        vec![waiting_agent("t1", "idle", "claude-code", 4242)],
    );
    let outcome = waiting_result(&mut app).await;
    assert!(outcome.waiting);
    app.on_waiting_result(outcome);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    serve.abort();
}

#[tokio::test]
async fn an_unoffered_method_turns_the_layer_off_quietly() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    // Neither probe method is offered: the conn still opens lazily on
    // the first eligible terminal, then runs no wire call.
    let answers = Arc::new(|_req: &Value| Value::Null);
    let serve = serve_all(
        rpc_rx,
        requests,
        &["doc.get", "machine.list", "terminal.list"],
        answers,
    );
    publish(&mut app, vec![waiting_agent("t1", "idle", "devin", 4242)]);
    let outcome = waiting_result(&mut app).await;
    assert!(!outcome.waiting);
    app.on_waiting_result(outcome);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Idle);
    // No probe request ever reached the core, and no notice fired.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    while let Ok(req) = recorded.try_recv() {
        let method = req["method"].as_str().unwrap();
        assert!(
            !matches!(method, "machine.exec" | "file.read"),
            "unoffered {method} was still called"
        );
    }
    assert!(app.notice.is_none());
    serve.abort();
}
