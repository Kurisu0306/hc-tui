//! Waiting over a `working` word: Claude Code keeps reporting `working`
//! while background tasks outlive its turn, and its sessions file says
//! `shell` then. The overlay presents Waiting for exactly that, keeps
//! `busy` Working, lets Blocked and real work win and drops with a new
//! turn. `waiting_working_alerts` covers alerts.
use super::waiting::{
    METHODS, agent_status_of, exec_result, publish, serve_all, waiting_agent, waiting_app,
    waiting_result,
};
use super::*;
use crate::chrome::status::AgentStatus;
use crate::waiting;
use hc_proto::terminal::Status;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

/// Claude on a `working` root whose message is `msg`.
pub(super) fn claude(
    address: &str,
    word: &str,
    msg: &str,
    pid: i32,
) -> hc_proto::terminal::Terminal {
    let mut term = waiting_agent(address, word, "claude-code", pid);
    term.status.as_mut().unwrap().msg = msg.into();
    term
}

/// Answers the home lookup and each `file.read` with the sessions file
/// of the pid in its path, reporting `status`.
fn sessions(status: &'static str) -> Arc<dyn Fn(&Value) -> Value + Send + Sync> {
    Arc::new(move |req: &Value| match req["method"].as_str() {
        Some("machine.exec") => exec_result("/home/user"),
        Some("file.read") => {
            let path = req["params"]["path"].as_str().unwrap();
            let pid = path
                .trim_start_matches("/home/user/.claude/sessions/")
                .trim_end_matches(".json");
            json!({
                "text": format!(r#"{{"pid":{pid},"status":"{status}"}}"#),
                "first": 1, "last": 1, "lines": 1,
            })
        }
        _ => Value::Null,
    })
}

/// Seed a verdict for `term`'s current fingerprint, as a landed probe.
pub(super) fn land(app: &mut App, term: &hc_proto::terminal::Terminal, waiting: bool) {
    app.on_waiting_result(crate::app::waiting::Outcome {
        address: term.address.clone(),
        fingerprint: waiting::Fingerprint::of(term).unwrap(),
        waiting,
        candidate: false,
    });
}

#[tokio::test]
async fn a_working_claude_whose_sessions_file_says_shell_shows_waiting() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let serve = serve_all(rpc_rx, requests, METHODS, sessions("shell"));
    publish(
        &mut app,
        vec![claude("t1", "working", "2 shells still running", 4242)],
    );
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Working);
    let outcome = waiting_result(&mut app).await;
    assert!(outcome.waiting);
    app.on_waiting_result(outcome);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    // Only the sessions file was read: no process listing on `working`.
    while let Ok(req) = recorded.try_recv() {
        assert_ne!(req["params"]["argv"][0], "ps", "listing ran on working");
    }
    serve.abort();
}

#[tokio::test]
async fn a_busy_sessions_file_keeps_working() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve_all(rpc_rx, requests, METHODS, sessions("busy"));
    publish(
        &mut app,
        vec![claude("t1", "working", "Review the parser", 4242)],
    );
    let outcome = waiting_result(&mut app).await;
    assert!(!outcome.waiting);
    app.on_waiting_result(outcome);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Working);
    // Not Waiting, yet a working word keeps the fast cadence: the turn
    // may end with the message unchanged.
    let probed = app.waiting["t1"].probed_at;
    assert_eq!(
        app.waiting_due,
        Some(probed + std::time::Duration::from_secs(3))
    );
    serve.abort();
}

#[tokio::test]
async fn an_idle_or_missing_sessions_file_leaves_working_unchanged() {
    let missing: Arc<dyn Fn(&Value) -> Value + Send + Sync> =
        Arc::new(|req: &Value| match req["method"].as_str() {
            Some("machine.exec") => exec_result("/home/user"),
            _ => Value::Null,
        });
    for answers in [sessions("idle"), missing] {
        let (mut app, rpc_rx) = waiting_app();
        let (requests, _recorded) = mpsc::channel(64);
        let serve = serve_all(rpc_rx, requests, METHODS, answers);
        publish(
            &mut app,
            vec![claude("t1", "working", "Review the parser", 4242)],
        );
        let outcome = waiting_result(&mut app).await;
        assert!(!outcome.waiting);
        app.on_waiting_result(outcome);
        assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Working);
        serve.abort();
    }
}

#[tokio::test]
async fn a_done_root_with_working_background_records_shows_waiting() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve_all(rpc_rx, requests, METHODS, sessions("shell"));
    let mut term = claude("t1", "done", "", 4242);
    term.records.insert(
        "task-1".into(),
        Status {
            state: "working".into(),
            app: "claude-code".into(),
            title: "Watch the build".into(),
            ..Status::default()
        },
    );
    publish(&mut app, vec![term]);
    // The most urgent record is the background task's `working`.
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Working);
    let outcome = waiting_result(&mut app).await;
    assert_eq!(outcome.fingerprint.record.as_deref(), Some("task-1"));
    assert!(outcome.waiting);
    app.on_waiting_result(outcome);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    serve.abort();
}

#[tokio::test]
async fn a_new_turn_keeps_waiting_only_until_the_reprobe_says_busy() {
    let (mut app, _rpc_rx) = waiting_app();
    let term = claude("t1", "working", "2 shells still running", 4242);
    publish(&mut app, vec![term.clone()]);
    land(&mut app, &term, true);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    // A turn starts: same word, the message moves to the task title.
    // Waiting stays, provisionally, until the probe answers.
    let turn = claude("t1", "working", "Review the parser", 4242);
    publish(&mut app, vec![turn.clone()]);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    assert!(app.waiting["t1"].reprobe);
    // A result probed for the old message lands late: it is dropped.
    land_stale(&mut app, &term);
    assert!(app.waiting["t1"].reprobe);
    // The reprobe answers `busy`: Working.
    land(&mut app, &turn, false);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Working);
    assert!(!app.waiting["t1"].reprobe);
}

#[tokio::test]
async fn a_shell_count_change_never_blinks_working() {
    let (mut app, _rpc_rx) = waiting_app();
    let two = claude("t1", "working", "2 shells still running", 4242);
    publish(&mut app, vec![two.clone()]);
    land(&mut app, &two, true);
    let one = claude("t1", "working", "1 shell still running", 4242);
    publish(&mut app, vec![one.clone()]);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    // The reprobe answers `shell`: still Waiting, nothing to repaint.
    let marks = app.sched.marks();
    land(&mut app, &one, true);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    assert_eq!(app.sched.marks(), marks, "an unchanged verdict repainted");
    assert!(!app.waiting["t1"].reprobe);
    // Any other change still drops at once: a new pid is a new run.
    publish(
        &mut app,
        vec![claude("t1", "working", "1 shell still running", 4343)],
    );
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Working);
    assert!(app.waiting.get("t1").is_none_or(|v| !v.waiting));
}

#[tokio::test]
async fn message_churn_reprobes_at_most_once_a_second() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let serve = serve_all(rpc_rx, requests, METHODS, sessions("busy"));
    publish(&mut app, vec![claude("t1", "working", "step 0", 4242)]);
    let outcome = waiting_result(&mut app).await;
    app.on_waiting_result(outcome);
    let probed = app.waiting["t1"].probed_at;
    // Messages move faster than the spacing: no probe before 1 s.
    for step in 1..=3 {
        app.view = crate::sidebar::fixture::view(
            vec![claude("t1", "working", &format!("step {step}"), 4242)],
            vec![],
        );
        app.reconcile_published_view();
    }
    assert!(app.waiting["t1"].reprobe);
    assert_eq!(
        app.waiting_due,
        Some(probed + std::time::Duration::from_secs(1))
    );
    app.tick_waiting(probed + std::time::Duration::from_millis(900));
    assert_eq!(app.waiting["t1"].probed_at, probed, "probed too soon");
    // At 1 s exactly one probe runs, for the latest message.
    app.tick_waiting(probed + std::time::Duration::from_secs(1));
    let outcome = waiting_result(&mut app).await;
    assert_eq!(
        outcome.fingerprint.turn_key,
        Some(("working".into(), "step 3".into()))
    );
    app.on_waiting_result(outcome);
    assert!(!app.waiting["t1"].reprobe);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let reads = std::iter::from_fn(|| recorded.try_recv().ok())
        .filter(|req| req["method"] == "file.read")
        .count();
    assert_eq!(reads, 2, "one read per spaced probe");
    serve.abort();
}

/// Deliver a waiting outcome for `old`'s fingerprint, whatever is live.
fn land_stale(app: &mut App, old: &hc_proto::terminal::Terminal) {
    app.on_waiting_result(crate::app::waiting::Outcome {
        address: old.address.clone(),
        fingerprint: waiting::Fingerprint::of(old).unwrap(),
        waiting: true,
        candidate: false,
    });
}

#[tokio::test]
async fn blocked_always_wins_over_waiting() {
    let (mut app, _rpc_rx) = waiting_app();
    let term = claude("t1", "working", "2 shells still running", 4242);
    publish(&mut app, vec![term.clone()]);
    land(&mut app, &term, true);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    // A permission prompt on a background record: Blocked, verdict gone.
    let mut asking = term.clone();
    asking.records.insert(
        "task-1".into(),
        Status {
            state: "blocked".into(),
            app: "claude-code".into(),
            ..Status::default()
        },
    );
    publish(&mut app, vec![asking]);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Blocked);
    assert!(app.waiting.is_empty());
}

#[tokio::test]
async fn real_work_in_the_same_tab_outranks_waiting_in_every_aggregate() {
    let (mut app, _rpc_rx) = waiting_app();
    let idle_watcher = claude("t1", "working", "1 shell still running", 4242);
    let busy = claude("t2", "working", "Review the parser", 4343);
    publish(&mut app, vec![idle_watcher.clone(), busy.clone()]);
    land(&mut app, &idle_watcher, true);
    land(&mut app, &busy, false);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    assert_eq!(agent_status_of(&app, "t2"), AgentStatus::Working);
    let snapshot = &app.projection.snapshot;
    assert_eq!(snapshot.tabs.len(), 1);
    assert_eq!(snapshot.tabs[0].agent_status, AgentStatus::Working);
    assert_eq!(snapshot.workspaces[0].agent_status, AgentStatus::Working);
    // With only the watcher left, Waiting feeds the tab and workspace.
    publish(&mut app, vec![idle_watcher.clone()]);
    land(&mut app, &idle_watcher, true);
    let snapshot = &app.projection.snapshot;
    assert_eq!(snapshot.tabs[0].agent_status, AgentStatus::Waiting);
    assert_eq!(snapshot.workspaces[0].agent_status, AgentStatus::Waiting);
}
