//! The worktree overlays as modals (issue #129): they eat paste and IME
//! text, own Ctrl+G and the clipboard, and a refused submit never wedges
//! the busy state.
use super::branch_probe_support::{Answers, ran, rpc_error, serve};
use super::floats::{pending, publish};
use super::worktree::WORKTREE_METHODS;
use super::*;
use crate::chrome::text_editor::TextEditor;
use crate::chrome::worktree::{
    WorktreeCreate, WorktreeOpen, WorktreeOpenEntry, WorktreeOverlay, WorktreeRemove,
};
use crate::input::KeybindAction as A;
use crate::sidebar::fixture::term;
use hc_vt::{Action, Key, Mods};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

fn create_overlay(creating: bool) -> WorktreeOverlay {
    WorktreeOverlay::Create(WorktreeCreate {
        machine: None,
        repo_name: "acme".into(),
        repo_root: "/home/user/acme".into(),
        directory: "/home/user/.herdr/worktrees".into(),
        branch: TextEditor::new("feat-x", true),
        checkout_path: "/home/user/.herdr/worktrees/acme/feat-x".into(),
        error: None,
        creating,
    })
}

fn open_overlay(search_focused: bool) -> WorktreeOverlay {
    WorktreeOverlay::Open(WorktreeOpen {
        machine: None,
        entries: vec![WorktreeOpenEntry {
            path: "/home/user/acme".into(),
            branch: Some("main".into()),
            is_linked_worktree: false,
            is_detached: false,
            open_workspace_id: None,
            label: "main".into(),
        }],
        selected: 0,
        query: TextEditor::default(),
        search_focused,
        error: None,
        opening: false,
    })
}

fn remove_overlay() -> WorktreeOverlay {
    WorktreeOverlay::Remove(WorktreeRemove {
        workspace_id: "w1".into(),
        machine: None,
        repo_root: "/home/user/acme".into(),
        path: "/home/user/.herdr/worktrees/acme/feat-x".into(),
        dirty: false,
        unpushed: Vec::new(),
        submodules: 0,
        locked: None,
        force_confirmation: false,
        error: None,
        removing: false,
    })
}

/// The origin a running worktree action holds: the connected core and
/// the active endpoint.
fn start_origin(app: &mut App) {
    app.view
        .core
        .get_or_insert_with(|| hc_proto::hello::CoreInfo {
            id: "core-test".into(),
            name: "core".into(),
            hostname: None,
        });
    app.worktree_origin = Some(super::super::worktree::WorktreeOrigin {
        core: app
            .view
            .core
            .as_ref()
            .map(|c| c.id.clone())
            .unwrap_or_default(),
        endpoint: app.projection.active_endpoint_id.clone(),
        machine: None,
    });
}

fn app_with_t1() -> App {
    let mut app = app();
    pending(&mut app);
    let mut t1 = term("t1");
    t1.created_ms = 1;
    publish(&mut app, vec![t1]);
    app.focused = Some("t1".into());
    app.sync_target();
    app
}

#[tokio::test]
async fn paste_and_ime_text_never_reach_the_pane_behind_a_worktree_overlay() {
    // Without an overlay the same events do reach the pane.
    let mut app = app_with_t1();
    app.on_input(input::UiEvent::Paste(b"abc".to_vec()), 120);
    app.on_input(input::UiEvent::Text("def".into()), 120);
    assert_eq!(app.pane.input_backlog().0, 2, "the setup forwards text");

    // Remove has no editor, an unfocused open has none, a create in
    // flight has none: each eats the text.
    for overlay in [
        remove_overlay(),
        open_overlay(false),
        create_overlay(true),
        open_overlay(true),
    ] {
        let mut app = app_with_t1();
        app.worktree = Some(overlay);
        app.on_input(input::UiEvent::Paste(b"abc".to_vec()), 120);
        app.on_input(input::UiEvent::Text("def".into()), 120);
        assert_eq!(app.pane.input_backlog().0, 0, "text leaked to the pane");
    }
}

#[tokio::test]
async fn an_open_worktree_overlay_owns_ctrl_g_and_the_clipboard() {
    let mut app = app_with_t1();
    app.worktree = Some(remove_overlay());
    app.on_input(
        input::UiEvent::Key(term_key(Key::Char('g'), Mods::CTRL, Action::Press)),
        120,
    );
    assert!(!app.keyboard_locked, "Ctrl+G must not lock behind a modal");
    assert!(app.clipboard_image_target().is_none());
}

/// A store that refuses (no live link): no outcome comes back, so the
/// busy state has to clear at once.
#[tokio::test]
async fn a_refused_create_submit_does_not_wedge_the_overlay() {
    let mut app = app_with_t1();
    start_origin(&mut app);
    app.worktree = Some(create_overlay(false));
    app.worktree_key(&term_key(Key::Enter, Mods::NONE, Action::Press));
    assert!(app.worktree_pending.is_none());
    let Some(WorktreeOverlay::Create(create)) = &app.worktree else {
        panic!("the overlay stays open");
    };
    assert!(!create.creating, "Esc must work again");
    app.worktree_key(&term_key(Key::Escape, Mods::NONE, Action::Press));
    assert!(app.worktree.is_none());
}

/// A branch git would read as an option never reaches `git worktree add`.
#[tokio::test]
async fn a_branch_that_looks_like_an_option_stays_in_the_overlay() {
    let mut app = app_with_t1();
    start_origin(&mut app);
    app.worktree = Some(create_overlay(false));
    if let Some(WorktreeOverlay::Create(create)) = &mut app.worktree {
        create.branch = crate::chrome::text_editor::TextEditor::new("--detach", true);
    }
    app.worktree_key(&term_key(Key::Enter, Mods::NONE, Action::Press));
    let Some(WorktreeOverlay::Create(create)) = &app.worktree else {
        panic!("the overlay stays open");
    };
    assert_eq!(
        create.error.as_deref(),
        Some("branch names cannot start with '-'")
    );
    assert!(!create.creating);
    assert_eq!(app.pending_actions, 0, "nothing was submitted");
}

#[tokio::test]
async fn a_refused_prepare_does_not_block_later_worktree_actions() {
    let mut app = app_with_t1();
    app.on_action(A::NewWorktree, 120);
    assert!(app.worktree_pending.is_none(), "the refusal released it");
    assert_eq!(app.pending_actions, 0);
}

#[tokio::test]
async fn a_stopped_action_worker_releases_a_worktree_step_in_flight() {
    let mut app = app_with_t1();
    app.worktree = Some(create_overlay(true));
    app.worktree_pending = Some(super::super::worktree::WorktreeStep {
        kind: super::super::worktree::WorktreePending::Add,
        seq: 1,
    });
    app.on_operation(None);
    assert!(app.worktree_pending.is_none());
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Create(c)) if !c.creating));
}

const REPO: &str = "/home/user/acme-shop";

fn exec_app() -> (App, mpsc::Receiver<crate::testcore::FakeCore>) {
    let (mut app, rpc_rx) = super::waiting::waiting_app();
    let mut t = term("t1");
    t.cwd = REPO.into();
    super::branch_probe_support::publish(&mut app, vec![t], &[]);
    app.view.core.as_mut().unwrap().id = "core-fake-1".into();
    app.focused = Some("t1".into());
    app.refresh_projection();
    (app, rpc_rx)
}

/// Answers: the repo facts, plus `probe` for the home probes. Records
/// the first word of every exec argv.
fn exec_answers(
    seen: Arc<Mutex<Vec<String>>>,
    probe: impl Fn(&str) -> Result<Value, Value> + Send + Sync + 'static,
) -> Answers {
    Arc::new(move |req| {
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let program = argv.first().cloned().unwrap_or_default();
        seen.lock().unwrap().push(program.clone());
        if program == "sh" || program == "powershell.exe" {
            return probe(&program);
        }
        ran(
            0,
            false,
            &format!("{REPO}\n{REPO}/.git\n{REPO}/.git\nmain\n"),
            "",
        )
    })
}

async fn run_new_worktree(
    app: &mut App,
    rpc_rx: mpsc::Receiver<crate::testcore::FakeCore>,
    answers: Answers,
) -> tokio::task::JoinHandle<()> {
    let (requests, _recorded) = mpsc::channel(64);
    let handle = serve(rpc_rx, requests, WORKTREE_METHODS, answers);
    app.on_action(A::NewWorktree, 120);
    super::worktree::settle(app).await;
    handle
}

#[tokio::test]
async fn a_failing_sh_probe_still_reaches_powershell() {
    let (mut app, rpc_rx) = exec_app();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let answers = exec_answers(seen.clone(), |program| match program {
        // The machine has no `sh`: the exec call itself errors.
        "sh" => rpc_error(-32000, "exec_failed"),
        _ => ran(0, false, "C:\\Users\\alice", ""),
    });
    let serve = run_new_worktree(&mut app, rpc_rx, answers).await;
    let Some(WorktreeOverlay::Create(create)) = &app.worktree else {
        panic!("expected the create overlay");
    };
    assert!(
        create.checkout_path.starts_with("C:/Users/alice/"),
        "{}",
        create.checkout_path
    );
    assert!(seen.lock().unwrap().iter().any(|p| p == "powershell.exe"));
    serve.abort();
}

#[tokio::test]
async fn a_denied_probe_fails_fast_without_trying_powershell() {
    let (mut app, rpc_rx) = exec_app();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let answers = exec_answers(seen.clone(), |_| rpc_error(-32000, "denied"));
    let serve = run_new_worktree(&mut app, rpc_rx, answers).await;
    assert!(app.worktree.is_none());
    assert_eq!(
        app.notice.as_ref().map(|n| n.body.as_str()),
        Some("This core denied machine.exec")
    );
    assert!(!seen.lock().unwrap().iter().any(|p| p == "powershell.exe"));
    serve.abort();
}

#[tokio::test]
async fn an_absolute_worktrees_directory_never_probes_the_home() {
    let (mut app, rpc_rx) = exec_app();
    app.shell.worktree_directory = "/srv/worktrees".into();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let answers = exec_answers(seen.clone(), |_| rpc_error(-32000, "denied"));
    let serve = run_new_worktree(&mut app, rpc_rx, answers).await;
    let Some(WorktreeOverlay::Create(create)) = &app.worktree else {
        panic!("expected the create overlay");
    };
    assert!(
        create
            .checkout_path
            .starts_with("/srv/worktrees/acme-shop/")
    );
    let seen = seen.lock().unwrap();
    assert!(!seen.iter().any(|p| p == "sh" || p == "powershell.exe"));
    serve.abort();
}
