//! The remove action's third review round (issue #129): the origin
//! machine, real key routing, dismissal cleanup, step correlation, the
//! close-then-exit order and the consent the screen must show.
use super::branch_probe_support::serve;
use super::worktree::{WORKTREE_METHODS, settle};
use super::worktree_remove_fixture::*;
use super::*;
use crate::chrome::worktree::{WorktreeOverlay, WorktreeRemove};
use crate::operations::Outcome;
use hc_vt::{Action, Key, Mods};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

fn overlay(app: &App) -> &WorktreeRemove {
    match &app.worktree {
        Some(WorktreeOverlay::Remove(remove)) => remove,
        _ => panic!("the remove confirmation is not open"),
    }
}

fn removals(recorded: &mut mpsc::Receiver<Value>) -> usize {
    let mut count = 0;
    while let Ok(req) = recorded.try_recv() {
        let remove = req["params"]["argv"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == "remove"));
        if remove {
            count += 1;
        }
    }
    count
}

fn key_event(key: Key, action: Action) -> input::UiEvent {
    input::UiEvent::Key(term_key(key, Mods::NONE, action))
}

macro_rules! fake_core {
    ($app:ident, $recorded:ident, $serve:ident, $state:expr) => {
        let ($app, rpc_rx) = linked_app();
        let mut $app = $app;
        let (requests, mut $recorded) = mpsc::channel(64);
        let $serve = serve(
            rpc_rx,
            requests,
            WORKTREE_METHODS,
            serve_answers(Arc::new($state)),
        );
        let _ = &mut $recorded;
    };
}

/// The overlay opens with the machine the action started on, however
/// the workspace reads later.
#[tokio::test]
async fn the_overlay_keeps_the_machine_the_action_started_on() {
    fake_core!(app, recorded, serve, RemoveAnswers::new());
    super::branch_probe_support::next_reply(&mut app).await;
    super::branch_probe_support::next_reply(&mut app).await;
    app.on_action(crate::input::KeybindAction::RemoveWorktree, 120);
    app.worktree_origin.as_mut().expect("origin").machine = Some("host-a".into());
    settle(&mut app).await;
    assert_eq!(overlay(&app).machine.as_deref(), Some("host-a"));
    serve.abort();
}

/// The workspace vanished while prepare ran: the action ends, and no
/// step falls back to the local host.
#[tokio::test]
async fn a_workspace_that_vanished_during_prepare_cancels_the_action() {
    fake_core!(app, recorded, serve, RemoveAnswers::new());
    super::branch_probe_support::next_reply(&mut app).await;
    super::branch_probe_support::next_reply(&mut app).await;
    app.on_action(crate::input::KeybindAction::RemoveWorktree, 120);
    exit_linked(&mut app);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    assert!(app.worktree_origin.is_none());
    assert_eq!(removals(&mut recorded), 0);
    serve.abort();
}

/// A held Enter arrives as `Repeat` through the real input path.
#[tokio::test]
async fn a_held_enter_through_input_routing_does_not_confirm() {
    fake_core!(app, recorded, serve, RemoveAnswers::new());
    open_remove(&mut app).await;
    app.on_input(key_event(Key::Enter, Action::Repeat), 120);
    assert_eq!(app.pending_actions, 0, "a repeat is not a fresh press");
    assert!(!overlay(&app).removing);
    app.on_input(key_event(Key::Enter, Action::Press), 120);
    assert_eq!(app.pending_actions, 1);
    serve.abort();
}

/// A timed-out wait must not carry to the next action.
#[tokio::test]
async fn esc_clears_a_timed_out_wait_and_the_origin() {
    fake_core!(app, recorded, serve, RemoveAnswers::new());
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await;
    settle(&mut app).await;
    app.tick_worktree_remove(Instant::now() + Duration::from_secs(11));
    assert!(app.worktree_remove_wait.is_some());
    app.worktree_key(&press(Key::Escape));
    assert!(app.worktree.is_none());
    assert!(app.worktree_remove_wait.is_none());
    assert!(app.worktree_origin.is_none());
    serve.abort();
}

/// A late `Ok` of a cancelled step must not drive the new action.
#[tokio::test]
async fn an_outcome_of_another_step_is_dropped() {
    fake_core!(app, recorded, serve, RemoveAnswers::new());
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    let seq = app.worktree_pending.as_ref().expect("in flight").seq;
    app.actions_completed = seq - 2;
    app.on_operation(Some(Ok(Outcome::WorktreeRemoveChecked {
        core: "core-fake-1".into(),
    })));
    assert!(app.worktree_pending.is_some(), "the step still waits");
    assert!(overlay(&app).removing);
    assert_eq!(app.pending_actions, 0, "no Close went out for it");
    serve.abort();
}

/// The terminals leaving the inventory is not enough: the removal waits
/// for the close request to succeed.
#[tokio::test]
async fn the_removal_waits_for_the_close_to_succeed() {
    fake_core!(app, recorded, serve, RemoveAnswers::new());
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // the re-checks pass; the Close goes out
    assert_eq!(app.pending_actions, 1);
    exit_linked(&mut app);
    assert_eq!(app.pending_actions, 1, "only the Close: no git removal yet");
    settle(&mut app).await; // the Close lands
    assert_eq!(app.pending_actions, 1, "now the git removal goes out");
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    assert_eq!(removals(&mut recorded), 1);
    serve.abort();
}

/// A resize makes last frame's "confirmation visible" stale.
#[tokio::test]
async fn a_resize_invalidates_what_the_last_frame_showed() {
    fake_core!(app, recorded, serve, RemoveAnswers::new());
    open_remove(&mut app).await;
    assert!(app.worktree_hits.confirm_visible);
    app.on_input(
        input::UiEvent::Resize {
            cols: 120,
            rows: 40,
        },
        120,
    );
    assert!(!app.worktree_hits.confirm_visible);
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 0);
    serve.abort();
}

/// Too narrow for `delete` and `esc cancel` side by side: no delete.
#[tokio::test]
async fn a_narrow_terminal_never_offers_a_clipped_delete() {
    fake_core!(app, recorded, serve, RemoveAnswers::new());
    open_remove(&mut app).await;
    app.area = (30, 40);
    draw_to(&mut app, 30, 40);
    assert!(!app.worktree_hits.confirm_visible);
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 0);
    serve.abort();
}

/// Files only a submodule's own status reveals count as dirty up front.
#[tokio::test]
async fn an_untracked_file_inside_a_submodule_warns_up_front() {
    let mut state = RemoveAnswers::new();
    state.submodule_config = Some("submodule.sub.path\nsub\0".into());
    state.submodule_status = "?? notes.txt\n".into();
    fake_core!(app, recorded, serve, state);
    open_remove(&mut app).await;
    assert!(overlay(&app).dirty);
    assert!(overlay(&app).force_confirmation);
    serve.abort();
}
