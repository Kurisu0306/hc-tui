//! The remove worktree action end to end on a fake official `hc`: the
//! confirmation, herdr-app's safety checks, the close-and-wait, and the
//! branch-preserving removal (issue #129).
use super::branch_probe_support::serve;
use super::worktree::{WORKTREE_METHODS, settle};
use super::worktree_remove_fixture::*;
use super::*;
use crate::chrome::worktree::WorktreeOverlay;
use crate::input::KeybindAction as A;
use hc_vt::Key;
use serde_json::json;
use std::sync::Arc;
use tokio::sync::mpsc;

#[tokio::test]
async fn remove_opens_the_confirmation_and_removes_after_the_terminals_exit() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let state = Arc::new(RemoveAnswers::new());
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, serve_answers(state));
    open_remove(&mut app).await;
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(screen.contains("delete worktree checkout?"), "{screen}");
    assert!(screen.contains(LINKED), "{screen}");
    assert!(
        screen.contains("The branch is not deleted. The workspace will close."),
        "{screen}"
    );
    assert!(screen.contains("↵ remove"), "{screen}");

    // Enter closes the space's terminals first.
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await; // the re-checks pass
    assert_eq!(app.pending_actions, 1, "the Close follows the re-checks");
    settle(&mut app).await; // the Close lands
    assert!(app.worktree_remove_wait.is_some());
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.removing));
    // Still live: the git removal must not run yet.
    app.tick_worktree_remove(std::time::Instant::now());
    assert_eq!(app.pending_actions, 0);

    // The program exits; the publish-driven tick submits the removal.
    exit_linked(&mut app);
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    assert!(app.worktree_remove_wait.is_none());

    let mut killed = false;
    let mut remove_argv = None;
    while let Ok(req) = recorded.try_recv() {
        if req["method"] == "terminal.kill" {
            assert_eq!(req["params"]["terminal"], json!("t2"));
            killed = true;
        }
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if argv.iter().any(|a| a == "remove") {
            remove_argv = Some(argv);
        }
    }
    assert!(killed, "the space's terminal was killed");
    assert_eq!(
        remove_argv.expect("git worktree remove ran"),
        ["git", "-C", REPO, "worktree", "remove", LINKED],
        "a clean checkout removes without --force and keeps the branch"
    );
    serve.abort();
}

#[tokio::test]
async fn a_dirty_checkout_warns_upfront_and_removes_with_force() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.status = vec![" M README.md\n".into()];
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(
        screen.contains("It has uncommitted changes: they will be lost."),
        "{screen}"
    );
    assert!(screen.contains("↵ delete anyway"), "{screen}");
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.force_confirmation));

    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // re-checks
    settle(&mut app).await; // Close
    exit_linked(&mut app);
    settle(&mut app).await; // removal
    assert!(app.worktree.is_none());
    let mut forced = false;
    while let Ok(req) = recorded.try_recv() {
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if argv.iter().any(|a| a == "remove") {
            forced = argv.iter().any(|a| a == "--force");
        }
    }
    assert!(forced, "the consented removal carries --force");
    serve.abort();
}

#[tokio::test]
async fn a_locked_worktree_refuses_the_removal() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.list = format!(
        "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\nworktree {LINKED}\nHEAD def\nbranch refs/heads/feat-x\nlocked keep until friday\n\n"
    );
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(
        screen.contains("This worktree is locked: keep until friday"),
        "{screen}"
    );
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 0, "locked refuses before any close");
    assert!(app.worktree.is_some());
    serve.abort();
}

#[tokio::test]
async fn unpushed_submodule_commits_warn_and_force() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.submodule_config = Some("submodule.sub.path\nsub\0".into());
    state.unpushed = true;
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    // The long warning wraps to the popup width (issue #129).
    assert!(screen.contains("Submodule sub has commits"), "{screen}");
    assert!(screen.contains("aren't pushed anywhere"), "{screen}");
    assert!(screen.contains("lost."), "{screen}");
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.force_confirmation));
    serve.abort();
}

#[tokio::test]
async fn risk_appearing_after_open_asks_for_consent_before_any_terminal_closes() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    // Clean at prepare, dirty at the confirm's re-check.
    state.status = vec![String::new(), " M README.md\n".into()];
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if !r.force_confirmation));
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // WorktreeRemoveChanged
    let Some(WorktreeOverlay::Remove(remove)) = &app.worktree else {
        panic!("the confirmation stays open for the new consent");
    };
    assert!(!remove.removing);
    assert!(remove.force_confirmation);
    assert_eq!(
        remove.error.as_deref(),
        Some("It changed since this opened. Enter again removes it anyway.")
    );
    assert_eq!(app.pending_actions, 0, "no Close was submitted");
    assert!(app.worktree_remove_wait.is_none());
    assert_eq!(kills(&mut recorded), 0, "the space's terminals stay alive");
    serve.abort();
}

#[tokio::test]
async fn a_checkout_locked_while_the_confirmation_was_open_keeps_its_terminals() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.list_later = Some(format!(
        "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\nworktree {LINKED}\nHEAD def\nbranch refs/heads/feat-x\nlocked keep until friday\n\n"
    ));
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.locked.is_none()));
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // the re-check refuses
    let Some(WorktreeOverlay::Remove(remove)) = &app.worktree else {
        panic!("the confirmation stays open");
    };
    assert!(!remove.removing);
    assert!(
        remove
            .error
            .as_deref()
            .is_some_and(|e| e.contains("keep until friday")),
        "{:?}",
        remove.error
    );
    assert_eq!(app.pending_actions, 0, "no Close was submitted");
    assert_eq!(kills(&mut recorded), 0, "the space's terminals stay alive");
    serve.abort();
}

#[tokio::test]
async fn a_refused_submit_releases_the_remove_confirmation() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let state = Arc::new(RemoveAnswers::new());
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, serve_answers(state));
    open_remove(&mut app).await;
    // The store went away: submit refuses and no outcome will come.
    app.operations = None;
    app.worktree_key(&press(Key::Enter));
    assert!(app.worktree_pending.is_none());
    let Some(WorktreeOverlay::Remove(remove)) = &app.worktree else {
        panic!("the confirmation stays open");
    };
    assert!(!remove.removing, "Esc must work again");
    assert_eq!(app.pending_actions, 0);
    app.worktree_key(&press(Key::Escape));
    assert!(app.worktree.is_none());
    serve.abort();
}

#[tokio::test]
async fn the_wait_deadline_surfaces_a_retry_and_enter_rearms_it() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let state = Arc::new(RemoveAnswers::new());
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, serve_answers(state));
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // re-checks
    settle(&mut app).await; // Close; t2 still live
    // Past the 10 s deadline with the program still writing.
    app.tick_worktree_remove(std::time::Instant::now() + std::time::Duration::from_secs(11));
    let Some(WorktreeOverlay::Remove(remove)) = &app.worktree else {
        panic!("the confirmation stays open");
    };
    assert!(!remove.removing);
    assert_eq!(
        remove.error.as_deref(),
        Some("The space's terminals haven't stopped yet. Press Enter to check again.")
    );
    // Enter re-arms the wait; the exit then completes the removal.
    app.worktree_key(&press(Key::Enter));
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.removing));
    assert_eq!(
        app.pending_actions, 0,
        "the retry waits, it does not re-close"
    );
    exit_linked(&mut app);
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    serve.abort();
}

#[tokio::test]
async fn remove_on_the_main_checkout_gets_a_notice() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let state = Arc::new(RemoveAnswers::new());
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, serve_answers(state));
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.on_action(A::RemoveWorktree, 120);
    assert_eq!(app.pending_actions, 0);
    assert_eq!(
        app.notice.as_ref().map(|n| n.body.as_str()),
        Some("This workspace is not a linked worktree checkout.")
    );
    serve.abort();
}
