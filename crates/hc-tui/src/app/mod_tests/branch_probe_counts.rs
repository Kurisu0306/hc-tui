//! The workspace branch probe's ahead/behind counts on a fake core: a
//! branch also asks for its counts against the upstream, and a counts
//! failure never blanks the branch.
use super::branch_probe_support::{
    Answers, METHODS, all_execs, denied, next_reply, publish, ran, serve,
};
use super::waiting::waiting_app;
use crate::sidebar::fixture::term;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

/// `rev-parse` says a branch; `rev-list` says `counts` (an `ran` reply).
fn counts_answers(counts: Result<Value, Value>) -> Answers {
    Arc::new(move |req| {
        if req["params"]["argv"][3] == "rev-list" {
            return counts.clone();
        }
        ran(
            0,
            false,
            "/home/user/proj\n/home/user/proj/.git\n/home/user/proj/.git\nfeature-a\n",
            "",
        )
    })
}

/// The workspace's `(branch, ahead/behind)` after one probe answered with
/// `counts` for the `rev-list`.
async fn branch_and_counts(
    counts: Result<Value, Value>,
) -> (Option<String>, Option<(usize, usize)>) {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve(rpc_rx, requests, METHODS, counts_answers(counts));
    publish(&mut app, vec![term("t1")], &[]);
    next_reply(&mut app).await;
    serve.abort();
    let workspace = &app.projection.snapshot.workspaces[0];
    (workspace.branch.clone(), workspace.git_ahead_behind)
}

#[tokio::test]
async fn a_branch_also_asks_for_its_counts_against_the_upstream() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let serve = serve(
        rpc_rx,
        requests,
        METHODS,
        counts_answers(ran(0, false, "2\t1\n", "")),
    );
    publish(&mut app, vec![term("t1")], &[]);
    next_reply(&mut app).await;
    let workspace = &app.projection.snapshot.workspaces[0];
    assert_eq!(workspace.git_ahead_behind, Some((2, 1)));
    let sent = all_execs(&mut recorded);
    assert_eq!(
        sent[1],
        json!({
            "argv": ["git", "-C", "/home/user/proj", "rev-list",
                     "--left-right", "--count", "HEAD...@{upstream}"],
            "on": null,
            "timeout": 5.0,
        })
    );
    assert_eq!(sent.len(), 2, "{sent:?}");
    serve.abort();
}

#[tokio::test]
async fn counts_that_fail_never_blank_the_branch() {
    let no_upstream = ran(128, false, "", "fatal: no upstream configured\n");
    for (what, counts) in [
        ("no upstream", no_upstream),
        ("timed out", ran(0, true, "2\t1\n", "")),
        ("garbage", ran(0, false, "nope\n", "")),
        ("denied", denied()),
    ] {
        let (branch, counts) = branch_and_counts(counts).await;
        assert_eq!(branch.as_deref(), Some("feature-a"), "{what}");
        assert_eq!(counts, None, "{what}");
    }
    let (_, zero) = branch_and_counts(ran(0, false, "0\t0\n", "")).await;
    assert_eq!(zero, Some((0, 0)), "in sync is known, not blank");
}

#[tokio::test]
async fn a_detached_head_asks_for_no_counts() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|_| {
        ran(
            0,
            false,
            "/home/user/proj\n/home/user/proj/.git\n/home/user/proj/.git\nHEAD\n",
            "",
        )
    });
    let serve = serve(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![term("t1")], &[]);
    next_reply(&mut app).await;
    assert_eq!(all_execs(&mut recorded).len(), 1, "no rev-list");
    assert_eq!(app.projection.snapshot.workspaces[0].git_ahead_behind, None);
    serve.abort();
}
