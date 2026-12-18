//! The workspace branch probe end to end on a fake core: the exact
//! `machine.exec` request, the branch in the sidebar, blank on every
//! failure, and no probe wherever the core's `repository_facts` apply.
use super::branch_probe_support::{
    Answers, METHODS, denied, execs, local_branch, next_reply, publish, ran, rpc_error, serve,
    workspace_menu,
};
use super::waiting::waiting_app;
use super::*;
use crate::sidebar::fixture::term;
use hc_proto::terminal::RepositoryFacts;
use serde_json::{Value, json};
use std::sync::Arc;

/// A record carrying the core's own `repository` facts, branch `main`.
fn fork_term() -> hc_proto::terminal::Terminal {
    let mut fork = term("t1");
    fork.repository = Some(RepositoryFacts {
        core_id: "id-host-b".into(),
        cwd: "/home/user/proj".into(),
        state: "ready".into(),
        auto_label: None,
        checkout: None,
        branch: Some("main".into()),
        ahead_behind: None,
    });
    fork
}

/// One local shell in `/home/user/proj` answered by `answer`: the
/// workspace branch the sidebar ends up with.
async fn branch_for(answer: Result<Value, Value>) -> Option<String> {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve(rpc_rx, requests, METHODS, Arc::new(move |_| answer.clone()));
    publish(&mut app, vec![term("t1")], &[]);
    next_reply(&mut app).await;
    serve.abort();
    local_branch(&app)
}

#[tokio::test]
async fn a_local_repo_shows_its_branch_without_repository_facts() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|_| {
        ran(
            0,
            false,
            "/home/user/proj\n/home/user/proj/.git\n/home/user/proj/.git\nfeature-a\n",
            "",
        )
    });
    let serve = serve(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![term("t1")], &[]);
    assert_eq!(local_branch(&app), None, "blank until git answers");
    next_reply(&mut app).await;
    assert_eq!(local_branch(&app).as_deref(), Some("feature-a"));
    let screen = screen_lines(&draw_to(&mut app, 100, 20)).join("\n");
    assert!(screen.contains("feature-a"), "branch not drawn:\n{screen}");
    // Exactly the read-only rev-parse, on the core's own machine.
    assert_eq!(
        execs(&mut recorded),
        vec![json!({
            "argv": ["git", "-C", "/home/user/proj", "rev-parse",
                     "--path-format=absolute", "--show-toplevel",
                     "--git-dir", "--git-common-dir", "--abbrev-ref", "HEAD"],
            "on": null,
            "timeout": 5.0,
        })]
    );
    serve.abort();
}

#[tokio::test]
async fn detached_head_non_repos_and_failures_stay_blank() {
    let detached = ran(
        0,
        false,
        "/home/user/proj\n/home/user/proj/.git\n/home/user/proj/.git\nHEAD\n",
        "",
    );
    let not_repo = ran(128, false, "", "fatal: not a git repository\n");
    let timed_out = ran(
        0,
        true,
        "/home/user/proj\n/home/user/proj/.git\n/home/user/proj/.git\nmain\n",
        "",
    );
    let unborn = ran(128, false, "/home/user/proj\nHEAD\n", "fatal: ambiguous\n");
    for (what, answer) in [
        ("detached", detached),
        ("not a repo", not_repo),
        ("timed out", timed_out),
        ("no commits", unborn),
        ("exec denied", denied()),
        ("machine unknown", rpc_error(-32000, "machine_unknown")),
    ] {
        assert_eq!(branch_for(answer).await, None, "{what}");
    }
}

#[tokio::test]
async fn a_core_without_exec_gets_no_request_and_stays_blank() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let methods: &'static [&'static str] = &["doc.get", "machine.list", "terminal.list"];
    let serve = serve(rpc_rx, requests, methods, Arc::new(|_| denied()));
    publish(&mut app, vec![term("t1")], &[]);
    let reply = next_reply(&mut app).await;
    assert_eq!(reply.answer, crate::workspace_branch::Answer::NONE);
    assert_eq!(local_branch(&app), None);
    assert!(
        execs(&mut recorded).is_empty(),
        "exec sent to a core without it"
    );
    serve.abort();
}

#[tokio::test]
async fn repository_facts_keep_the_probe_off() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|_| {
        ran(
            0,
            false,
            "/home/user/proj\n/home/user/proj/.git\n/home/user/proj/.git\nprobed\n",
            "",
        )
    });
    let serve = serve(rpc_rx, requests, METHODS, answers);
    // A core that advertises the feature: nothing is asked at all.
    publish(
        &mut app,
        vec![term("t1")],
        &[hc_proto::hello::feature::REPOSITORY_FACTS],
    );
    assert!(app.branch.checks.is_empty() && app.branch.due.is_none());
    // A record carrying the core's own facts (a fork behind an official
    // core): never asked, and its workspace keeps the core's value.
    publish(&mut app, vec![fork_term()], &[]);
    assert!(app.branch.checks.is_empty());
    assert_eq!(local_branch(&app).as_deref(), Some("main"));
    // The sentinel: the same harness does see a probe once facts go.
    publish(&mut app, vec![term("t1")], &[]);
    next_reply(&mut app).await;
    assert_eq!(local_branch(&app).as_deref(), Some("probed"));
    assert_eq!(execs(&mut recorded).len(), 1);
    serve.abort();
}

#[tokio::test]
async fn a_refused_machine_is_not_asked_again_while_others_are() {
    // Exec denied to this client, a machine whose core has no exec, and
    // params it rejects: each holds for the connection's life.
    for kind in ["denied", "unknown_method", "invalid_params"] {
        let code = match kind {
            "unknown_method" => -32601,
            "invalid_params" => -32602,
            _ => -32000,
        };
        refused_machine_is_not_asked_again(kind, rpc_error(code, kind)).await;
    }
}

async fn refused_machine_is_not_asked_again(kind: &str, refusal: Result<Value, Value>) {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(move |req| {
        if req["params"]["on"] == "host-a" {
            refusal.clone()
        } else {
            ran(
                0,
                false,
                "/home/user/proj\n/home/user/proj/.git\n/home/user/proj/.git\nmain\n",
                "",
            )
        }
    });
    let serve = serve(rpc_rx, requests, METHODS, answers);
    let remote = term("host-a/t2");
    publish(&mut app, vec![term("t1"), remote.clone()], &[]);
    next_reply(&mut app).await;
    next_reply(&mut app).await;
    let first = execs(&mut recorded);
    assert_eq!(first.len(), 2, "{kind}: one exec per machine: {first:?}");
    assert!(first.iter().any(|exec| exec["on"] == "host-a"), "{first:?}");
    // Both folders move: local asks again, host-a is answered blank
    // without a request.
    let mut local = term("t1");
    local.cwd = "/home/user/other".into();
    let mut moved = remote;
    moved.cwd = "/home/user/other".into();
    publish(&mut app, vec![local, moved], &[]);
    let replies = [next_reply(&mut app).await, next_reply(&mut app).await];
    let reply = replies
        .iter()
        .find(|reply| reply.ask.machine.as_deref() == Some("host-a"))
        .expect("host-a answered");
    assert_eq!(
        reply.answer,
        crate::workspace_branch::Answer::NONE,
        "{kind}"
    );
    let second = execs(&mut recorded);
    assert_eq!(second.len(), 1, "{kind}: host-a asked again: {second:?}");
    assert_eq!(second[0]["on"], Value::Null);
    serve.abort();
}

#[tokio::test]
async fn the_probe_reasks_on_a_turn_end_or_the_fallback_only() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|_| {
        ran(
            0,
            false,
            "/home/user/proj\n/home/user/proj/.git\n/home/user/proj/.git\nmain\n",
            "",
        )
    });
    let serve = serve(rpc_rx, requests, METHODS, answers);
    publish(&mut app, vec![term("t1")], &[]);
    next_reply(&mut app).await;
    let asked = app.branch.checks["t1"].at;
    assert_eq!(
        app.branch.due,
        Some(asked + crate::workspace_branch::FALLBACK)
    );
    // Nothing changed: a publish asks nothing.
    publish(&mut app, vec![term("t1")], &[]);
    assert_eq!(app.branch.checks["t1"].at, asked);
    // A turn ended: asked again.
    let mut turned = term("t1");
    turned.turn = 1;
    publish(&mut app, vec![turned], &[]);
    next_reply(&mut app).await;
    // The fallback deadline: asked again with nothing else changed.
    let at = app.branch.checks["t1"].at;
    app.tick_branch(at + crate::workspace_branch::FALLBACK);
    next_reply(&mut app).await;
    assert_eq!(execs(&mut recorded).len(), 3);
    serve.abort();
}

#[tokio::test]
async fn checkout_facts_offer_the_worktree_items_on_every_core() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, _recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|_| {
        ran(
            0,
            false,
            "/home/user/proj\n/home/user/proj/.git\n/home/user/proj/.git\nmain\n",
            "",
        )
    });
    let serve = serve(rpc_rx, requests, METHODS, answers);
    let git = ["Rename", "Close", "New worktree", "Open worktree..."];
    // Official `hc`: the probe's checkout facts offer the items too —
    // the actions run git through machine.exec (issue #129).
    publish(&mut app, vec![term("t1")], &[]);
    next_reply(&mut app).await;
    assert_eq!(local_branch(&app).as_deref(), Some("main"));
    assert_eq!(workspace_menu(&mut app), git);
    // The core's own facts, advertised or on a fork record behind an
    // official core: the worktree items as before.
    let fork = hc_proto::hello::feature::REPOSITORY_FACTS;
    for features in [&[fork][..], &[]] {
        publish(&mut app, vec![fork_term()], features);
        assert_eq!(local_branch(&app).as_deref(), Some("main"), "{features:?}");
        assert_eq!(workspace_menu(&mut app), git, "{features:?}");
    }
    serve.abort();
}
