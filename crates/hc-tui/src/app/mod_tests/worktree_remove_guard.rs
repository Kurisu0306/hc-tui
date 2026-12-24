//! The remove action's safety guards (issue #129, review round 2): what
//! the re-checks refuse, how a core change or a stray error leaves the
//! flow alone, how a timed-out wait waits for the user, and what the
//! confirmation must show before Enter deletes anything.
use super::agent_fixtures::{grouped_app, spaced, workspace_of};
use super::branch_probe_support::serve;
use super::worktree::{WORKTREE_METHODS, settle};
use super::worktree_remove_fixture::*;
use super::*;
use crate::chrome::snapshot::ClientEndpointId;
use crate::chrome::worktree::{WorktreeOverlay, WorktreeRemove};
use crate::input::KeybindAction as A;
use crate::sidebar::fixture::machine;
use hc_vt::{Action, Key, Mods};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Every recorded `git worktree remove` argv.
fn removals(recorded: &mut mpsc::Receiver<Value>) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    while let Ok(req) = recorded.try_recv() {
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if argv.iter().any(|a| a == "remove") {
            out.push(argv);
        }
    }
    out
}

fn overlay(app: &App) -> &WorktreeRemove {
    match &app.worktree {
        Some(WorktreeOverlay::Remove(remove)) => remove,
        _ => panic!("the remove confirmation is not open"),
    }
}

// ---- the re-checks refuse before any terminal closes ------------------------

#[tokio::test]
async fn a_checkout_missing_from_the_list_refuses_before_any_terminal_closes() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    // The checkout vanished while the confirmation was open.
    state.list_later = Some(format!(
        "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\n"
    ));
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await;
    let error = overlay(&app).error.clone().expect("a refusal");
    assert!(error.contains("does not list"), "{error}");
    assert_eq!(app.pending_actions, 0, "no Close was submitted");
    assert_eq!(kills(&mut recorded), 0, "the space's terminals stay alive");
    serve.abort();
}

#[tokio::test]
async fn a_prunable_checkout_refuses_before_any_terminal_closes() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.list_later = Some(format!(
        "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\nworktree {LINKED}\nHEAD def\nbranch refs/heads/feat-x\nprunable gitdir file points to non-existent location\n\n"
    ));
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await;
    let error = overlay(&app).error.clone().expect("a refusal");
    assert!(error.contains("no longer tracks"), "{error}");
    assert_eq!(kills(&mut recorded), 0);
    serve.abort();
}

/// The probe called the workspace linked, but the folder `prepare`
/// resolved is the main checkout: remove must not target it.
#[tokio::test]
async fn prepare_refuses_remove_when_the_folder_is_the_main_checkout() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.prepare_sees_main = true;
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    super::branch_probe_support::next_reply(&mut app).await;
    super::branch_probe_support::next_reply(&mut app).await;
    app.on_action(A::RemoveWorktree, 120);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    assert_eq!(
        app.notice.as_ref().map(|n| n.body.as_str()),
        Some("This workspace is not a linked worktree checkout.")
    );
    serve.abort();
}

// ---- submodules: warn when git forces, fail closed on doubt ------------------

#[tokio::test]
async fn a_clean_submodule_checkout_warns_and_the_removal_is_forced() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.submodule_config = Some("submodule.sub.path\nsub\0".into());
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    assert_eq!(overlay(&app).submodules, 1);
    assert!(!overlay(&app).force_confirmation, "nothing is at risk");
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(screen.contains("1 submodule"), "{screen}");
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // re-checks
    settle(&mut app).await; // Close
    exit_linked(&mut app);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    let removals = removals(&mut recorded);
    assert!(removals[0].iter().any(|a| a == "--force"), "{removals:?}");
    serve.abort();
}

#[tokio::test]
async fn a_submodule_that_appears_while_the_confirmation_is_open_asks_again() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.config_later = Some("submodule.sub.path\nsub\0".into());
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    assert_eq!(overlay(&app).submodules, 0);
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await;
    assert_eq!(overlay(&app).submodules, 1, "the new warning shows");
    assert!(overlay(&app).error.is_some());
    assert_eq!(app.pending_actions, 0, "no Close was submitted");
    assert_eq!(kills(&mut recorded), 0);
    serve.abort();
}

#[tokio::test]
async fn an_unexpected_submodule_config_failure_blocks_the_removal() {
    for (code, truncated, stderr) in [
        (128, false, "fatal: bad config line 3 in file .gitmodules"),
        (0, true, ""),
        (2, false, ""),
    ] {
        let (mut app, rpc_rx) = linked_app();
        let (requests, _recorded) = mpsc::channel(64);
        let mut state = RemoveAnswers::new();
        state.config_failure = Some((code, truncated, stderr));
        let serve = serve(
            rpc_rx,
            requests,
            WORKTREE_METHODS,
            serve_answers(Arc::new(state)),
        );
        super::branch_probe_support::next_reply(&mut app).await;
        super::branch_probe_support::next_reply(&mut app).await;
        app.on_action(A::RemoveWorktree, 120);
        settle(&mut app).await;
        assert!(
            app.worktree.is_none(),
            "code {code} truncated {truncated}: no confirmation without the check"
        );
        assert_eq!(
            app.notice.as_ref().map(|n| n.title.as_str()),
            Some("Unavailable")
        );
        serve.abort();
    }
}

// ---- core and endpoint fencing ------------------------------------------------

#[tokio::test]
async fn a_core_change_cancels_the_open_confirmation() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(RemoveAnswers::new())),
    );
    open_remove(&mut app).await;
    app.view.core.as_mut().unwrap().id = "core-other".into();
    app.reconcile_published_view();
    assert!(app.worktree.is_none());
    assert!(app.worktree_origin.is_none());
    assert_eq!(
        app.notice.as_ref().map(|n| n.title.as_str()),
        Some("Action unavailable")
    );
    serve.abort();
}

#[tokio::test]
async fn a_core_change_during_the_wait_never_submits_the_removal() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(RemoveAnswers::new())),
    );
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // re-checks
    settle(&mut app).await; // Close; the wait is armed
    assert!(app.worktree_remove_wait.is_some());
    // The client reconnects to another core whose inventory lacks the
    // old terminals: that must not read as "every terminal exited".
    app.view.core.as_mut().unwrap().id = "core-other".into();
    app.reconcile_published_view();
    assert!(app.worktree.is_none());
    assert!(app.worktree_remove_wait.is_none());
    assert!(app.worktree_pending.is_none());
    assert_eq!(app.pending_actions, 0, "no removal went to the new core");
    assert!(removals(&mut recorded).is_empty());
    serve.abort();
}

#[tokio::test]
async fn an_outcome_from_another_core_releases_the_busy_overlay() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(RemoveAnswers::new())),
    );
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    assert!(overlay(&app).removing);
    app.on_worktree_remove_checked("core-other");
    assert!(app.worktree.is_none(), "the stale overlay is dismissed");
    assert!(app.worktree_pending.is_none());
    // A late outcome of the cancelled action changes nothing.
    app.on_worktree_removed("core-fake-1");
    assert!(app.worktree.is_none());
    serve.abort();
}

#[tokio::test]
async fn a_workspace_id_reads_its_machine_from_its_own_endpoint() {
    let app = grouped_app(
        vec![spaced("t1", "S", 0), spaced("host-a/t3", "S", 0)],
        vec![machine("host-a", "connected")],
    );
    let id = workspace_of(&app, "S");
    let remote = ClientEndpointId::Remote("host-a".into());
    assert_eq!(
        app.workspace_machine_in(Some(&remote), &id).as_deref(),
        Some("host-a")
    );
    // The same id on the local endpoint stays local, whichever endpoint
    // lists it first.
    let local = ClientEndpointId::Local;
    let local_ids: Vec<_> = app
        .endpoint_snapshot(&local)
        .map(|s| {
            s.workspaces
                .iter()
                .map(|w| w.workspace_id.clone())
                .collect()
        })
        .unwrap_or_default();
    for id in local_ids {
        assert_eq!(app.workspace_machine_in(Some(&local), &id), None);
    }
}

// ---- the wait and the store's answers --------------------------------------------

#[tokio::test]
async fn a_timed_out_wait_removes_nothing_until_the_user_presses_enter() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(RemoveAnswers::new())),
    );
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await;
    settle(&mut app).await;
    app.tick_worktree_remove(Instant::now() + Duration::from_secs(11));
    let wait = app.worktree_remove_wait.as_ref().expect("the wait stays");
    assert!(wait.deadline.is_none(), "an expired deadline is disarmed");
    // The program exits later on its own: still no automatic removal.
    exit_linked(&mut app);
    assert_eq!(app.pending_actions, 0);
    assert!(!overlay(&app).removing);
    // Enter retries, and the removal goes out.
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    assert_eq!(removals(&mut recorded).len(), 1);
    serve.abort();
}

#[tokio::test]
async fn an_unrelated_error_does_not_end_the_worktree_step_in_flight() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(RemoveAnswers::new())),
    );
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    let step = app
        .worktree_pending
        .as_ref()
        .expect("the re-check is in flight");
    let step_seq = step.seq;
    // An earlier request (say a focus write) fails first: store results
    // arrive in submit order, so it is the one before the step.
    app.actions_completed = step_seq - 2;
    app.on_operation(Some(Err("focus write failed".into())));
    assert!(app.worktree_pending.is_some(), "not this step's error");
    assert!(overlay(&app).removing);
    // The step's own error lands in the overlay.
    app.actions_completed = step_seq - 1;
    app.on_operation(Some(Err("git exploded".into())));
    assert!(app.worktree_pending.is_none());
    assert_eq!(overlay(&app).error.as_deref(), Some("git exploded"));
    assert!(!overlay(&app).removing);
    serve.abort();
}

// ---- what Enter may confirm --------------------------------------------------------

#[tokio::test]
async fn a_held_enter_does_not_confirm_the_removal() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(RemoveAnswers::new())),
    );
    open_remove(&mut app).await;
    app.worktree_key(&term_key(Key::Enter, Mods::NONE, Action::Repeat));
    assert_eq!(app.pending_actions, 0, "a repeat is not a fresh press");
    assert!(!overlay(&app).removing);
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 1);
    serve.abort();
}

#[tokio::test]
async fn enter_does_not_confirm_a_deletion_the_screen_cannot_show() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(RemoveAnswers::new())),
    );
    open_remove(&mut app).await;
    // A terminal too short for the path, the warnings and the buttons.
    app.area = (60, 6);
    draw_to(&mut app, 60, 6);
    assert!(!app.worktree_hits.confirm_visible);
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 0);
    assert!(!overlay(&app).removing);
    // Back at a normal size the whole confirmation shows.
    app.area = (120, 40);
    draw_to(&mut app, 120, 40);
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 1);
    serve.abort();
}
