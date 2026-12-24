//! The worktree new/open actions end to end on a fake official `hc`:
//! the keybind/menu entry, the machine.exec git sequences, the overlays,
//! and the unnamed workspace the checkout opens (issue #129).
use super::branch_probe_support::{Answers, publish, ran, rpc_error, serve};
use super::waiting::waiting_app;
use super::*;
use crate::chrome::worktree::WorktreeOverlay;
use crate::input::KeybindAction as A;
use crate::sidebar::fixture::term;
use crate::testcore::{self, FakeCore};
use hc_vt::{Action, Key, Mods};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

/// The probe's methods plus the workspace creation's and the remove
/// action's close flow.
pub(super) const WORKTREE_METHODS: &[&str] = &[
    "machine.exec",
    "doc.get",
    "doc.set",
    "terminal.run",
    "terminal.get",
    "terminal.kill",
    "machine.list",
    "terminal.list",
];

const REPO: &str = "/home/user/acme-shop";
const LINKED: &str = "/home/user/.herdr/worktrees/acme-shop/feat-x";
const WORKTREES: &str = "/home/user/.herdr/worktrees";

/// One operation result, applied like the runtime does.
pub(super) async fn settle(app: &mut App) {
    let result = tokio::time::timeout(
        testcore::DEADLINE,
        App::operation_result(&mut app.operations),
    )
    .await
    .unwrap();
    app.on_operation(result);
}

fn press(key: Key) -> input::TerminalKey {
    term_key(key, Mods::NONE, Action::Press)
}

/// A focused checkout terminal on the official core, the core id matched
/// to the fake hello so the store's identity fence passes.
fn checkout_app(cwd: &str) -> (App, mpsc::Receiver<FakeCore>) {
    let (mut app, rpc_rx) = waiting_app();
    let mut t = term("t1");
    t.cwd = cwd.into();
    publish(&mut app, vec![t], &[]);
    app.view.core.as_mut().unwrap().id = "core-fake-1".into();
    app.focused = Some("t1".into());
    app.refresh_projection();
    (app, rpc_rx)
}

/// The git answers every test shares: rev-parse facts (the probe's third
/// line is ignored by the action's two-line read), the machine home, a
/// missing branch on show-ref, and a successful add.
fn git_answers(
    extra: impl Fn(&[String]) -> Option<Result<Value, Value>> + Send + Sync + 'static,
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
        if let Some(answer) = extra(&argv) {
            return answer;
        }
        if argv.first().is_some_and(|p| p == "sh") {
            return ran(0, false, "/home/user", "");
        }
        if argv.iter().any(|a| a == "show-ref") {
            return ran(1, false, "", "");
        }
        if argv.iter().any(|a| a == "add") {
            return ran(0, false, "", "");
        }
        // rev-parse answers for the folder asked about (argv[2] after
        // `git -C`): a worktrees-root folder is a linked checkout.
        let cwd = argv.get(2).cloned().unwrap_or_default();
        if cwd.starts_with(WORKTREES) {
            return ran(
                0,
                false,
                &format!("{cwd}\n{REPO}/.git/worktrees/feat-x\n{REPO}/.git\nfeat-x\n"),
                "",
            );
        }
        ran(
            0,
            false,
            &format!("{REPO}\n{REPO}/.git\n{REPO}/.git\nmain\n"),
            "",
        )
    })
}

/// Every recorded `terminal.run` request.
fn runs(recorded: &mut mpsc::Receiver<Value>) -> Vec<Value> {
    let mut out = Vec::new();
    while let Ok(req) = recorded.try_recv() {
        if req["method"] == "terminal.run" {
            out.push(req);
        }
    }
    out
}

#[tokio::test]
async fn new_worktree_opens_the_create_overlay_with_a_generated_branch() {
    let (mut app, rpc_rx) = checkout_app(REPO);
    let (requests, mut recorded) = mpsc::channel(64);
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, git_answers(|_| None));
    app.on_action(A::NewWorktree, 120);
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await;
    let Some(WorktreeOverlay::Create(create)) = &app.worktree else {
        panic!(
            "expected the create overlay, got {:?}",
            app.worktree.as_ref().map(|_| "other")
        );
    };
    assert!(create.branch.as_str().starts_with("worktree/"));
    assert!(
        create
            .checkout_path
            .starts_with(&format!("{WORKTREES}/acme-shop/worktree-"))
    );
    assert_eq!(create.repo_root, REPO);
    assert!(create.error.is_none() && !create.creating);
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(screen.contains("new worktree"), "{screen}");
    assert!(
        screen.contains(" branch") && screen.contains(" checkout"),
        "{screen}"
    );
    // Esc closes it without running anything else.
    app.worktree_key(&press(Key::Escape));
    assert!(app.worktree.is_none());
    assert!(runs(&mut recorded).is_empty());
    serve.abort();
}

#[tokio::test]
async fn windows_machines_answer_the_home_probe_through_powershell() {
    let (mut app, rpc_rx) = checkout_app(REPO);
    let (requests, _recorded) = mpsc::channel(64);
    // No `sh` on the machine: the fallback probes PowerShell.
    let answers = git_answers(|argv| {
        if argv.first().is_some_and(|p| p == "sh") {
            return Some(ran(1, false, "", ""));
        }
        if argv.first().is_some_and(|p| p == "powershell.exe") {
            return Some(ran(0, false, "C:\\Users\\alice", ""));
        }
        None
    });
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, answers);
    app.on_action(A::NewWorktree, 120);
    settle(&mut app).await;
    let Some(WorktreeOverlay::Create(create)) = &app.worktree else {
        panic!("expected the create overlay");
    };
    assert!(
        create
            .checkout_path
            .starts_with("C:/Users/alice/.herdr/worktrees/acme-shop/"),
        "{}",
        create.checkout_path
    );
    serve.abort();
}

#[tokio::test]
async fn create_submit_adds_the_worktree_and_opens_an_unnamed_workspace() {
    let (mut app, rpc_rx) = checkout_app(REPO);
    let (requests, mut recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|req| match req["method"].as_str() {
        Some("terminal.run") => {
            let mut terminal = testcore::minimal_terminal();
            terminal["address"] = json!("t9");
            terminal["cwd"] = req["params"]["cwd"].clone();
            Ok(terminal)
        }
        Some("doc.set") => Ok(json!({"version": 2})),
        _ => git_answers(|_| None)(req),
    });
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, answers);
    app.on_action(A::NewWorktree, 120);
    settle(&mut app).await;
    // Type a branch name (replace-on-type) — the preview follows it.
    assert!(app.insert_worktree_text("feat-x"));
    let path = match &app.worktree {
        Some(WorktreeOverlay::Create(create)) => {
            assert_eq!(create.branch.as_str(), "feat-x");
            assert_eq!(
                create.checkout_path,
                format!("{WORKTREES}/acme-shop/feat-x")
            );
            create.checkout_path.clone()
        }
        _ => panic!("expected the create overlay"),
    };
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await; // WorktreeAdded opens the workspace creation
    assert!(app.worktree.is_none());
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await; // the creation lands
    assert_eq!(app.pending_actions, 0);
    assert!(
        app.notice.is_none(),
        "{:?}",
        app.notice.as_ref().map(|n| &n.body)
    );

    let mut show_ref = None;
    let mut add = None;
    let mut adoption = None;
    let mut all = Vec::new();
    while let Ok(req) = recorded.try_recv() {
        all.push(req.clone());
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if argv.iter().any(|a| a == "show-ref") {
            show_ref = Some(argv.clone());
        }
        if argv.iter().any(|a| a == "add") {
            add = Some(argv.clone());
        }
        if req["method"] == "doc.set" {
            let adoptions = req["params"]["value"]["adoptions"].as_object().unwrap();
            adoption = adoptions.values().next().cloned();
        }
    }
    assert_eq!(
        show_ref.expect("show-ref ran"),
        [
            "git",
            "-C",
            REPO,
            "show-ref",
            "--verify",
            "--quiet",
            "refs/heads/feat-x"
        ]
    );
    assert_eq!(
        add.expect("worktree add ran"),
        [
            "git", "-C", REPO, "worktree", "add", "-b", "feat-x", "--", &path, "HEAD"
        ]
    );
    let run: Vec<Value> = all
        .iter()
        .filter(|req| req["method"] == "terminal.run")
        .cloned()
        .collect();
    assert_eq!(run.len(), 1, "one workspace terminal");
    assert_eq!(run[0]["params"]["cwd"], json!(path));
    assert_eq!(run[0]["params"]["on"], Value::Null);
    assert_eq!(run[0]["params"]["keep"], true);
    // The space stays auto-labeled after the checkout folder (basename),
    // never a custom name — herdr-app leaves it unnamed.
    let adoption = adoption.expect("an adoption");
    assert_eq!(adoption["name"], json!("feat-x"));
    assert_eq!(adoption["custom_label"], json!(false));
    serve.abort();
}

#[tokio::test]
async fn open_worktree_lists_checkouts_and_opens_the_selected_one() {
    let (mut app, rpc_rx) = checkout_app(REPO);
    let (requests, mut recorded) = mpsc::channel(64);
    let list = format!(
        "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\nworktree {LINKED}\nHEAD def\nbranch refs/heads/feat-x\n\nworktree /home/user/stale\nHEAD aaa\nprunable stale\n\n"
    );
    let answers: Answers = Arc::new(move |req| match req["method"].as_str() {
        Some("terminal.run") => {
            let mut terminal = testcore::minimal_terminal();
            terminal["address"] = json!("t9");
            terminal["cwd"] = req["params"]["cwd"].clone();
            Ok(terminal)
        }
        Some("doc.set") => Ok(json!({"version": 2})),
        _ => {
            let list = list.clone();
            git_answers(move |argv| {
                argv.iter()
                    .any(|a| a == "list")
                    .then(|| ran(0, false, &list, ""))
            })(req)
        }
    });
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, answers);
    app.on_action(A::OpenWorktree, 120);
    settle(&mut app).await;
    let Some(WorktreeOverlay::Open(open)) = &app.worktree else {
        panic!("expected the open overlay");
    };
    // The prunable entry is filtered; the main checkout reads as open.
    assert_eq!(open.entries.len(), 2);
    assert_eq!(open.entries[0].label, "main");
    assert_eq!(open.entries[0].status_label(), "open");
    assert_eq!(open.entries[1].label, "feat-x");
    assert_eq!(open.entries[1].status_label(), "");
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(
        screen.contains("open worktree") && screen.contains("2 checkouts"),
        "{screen}"
    );
    // Down selects the linked checkout; Enter opens a workspace on it.
    app.worktree_key(&press(Key::ArrowDown));
    app.worktree_key(&press(Key::Enter));
    assert!(app.worktree.is_none());
    settle(&mut app).await;
    assert_eq!(app.pending_actions, 0);
    let run = runs(&mut recorded);
    assert_eq!(run.len(), 1);
    assert_eq!(run[0]["params"]["cwd"], json!(LINKED));
    serve.abort();
}

#[tokio::test]
async fn open_existing_checkout_focuses_its_workspace_without_a_new_terminal() {
    let (mut app, rpc_rx) = waiting_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut main_t = term("t1");
    main_t.cwd = REPO.into();
    let mut linked_t = term("t2");
    linked_t.cwd = LINKED.into();
    publish(&mut app, vec![main_t, linked_t], &[]);
    app.view.core.as_mut().unwrap().id = "core-fake-1".into();
    app.focused = Some("t1".into());
    app.refresh_projection();
    let list = format!(
        "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\nworktree {LINKED}\nHEAD def\nbranch refs/heads/feat-x\n\n"
    );
    let answers = git_answers({
        let list = list.clone();
        move |argv| {
            argv.iter()
                .any(|a| a == "list")
                .then(|| ran(0, false, &list, ""))
        }
    });
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, answers);
    app.on_action(A::OpenWorktree, 120);
    settle(&mut app).await;
    let Some(WorktreeOverlay::Open(open)) = &app.worktree else {
        panic!("expected the open overlay");
    };
    assert_eq!(open.entries[1].status_label(), "open");
    app.worktree_key(&press(Key::ArrowDown));
    app.worktree_key(&press(Key::Enter));
    assert!(app.worktree.is_none());
    assert_eq!(app.focused.as_deref(), Some("t2"));
    assert_eq!(app.pending_actions, 0, "no creation for an open checkout");
    assert!(runs(&mut recorded).is_empty());
    serve.abort();
}

#[tokio::test]
async fn new_and_open_refuse_a_linked_worktree_source() {
    let (mut app, rpc_rx) = checkout_app(LINKED);
    let (requests, _recorded) = mpsc::channel(64);
    let answers = git_answers(|_| None);
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, answers);
    // Let the probe derive the linked identity first.
    super::branch_probe_support::next_reply(&mut app).await;
    for action in [A::NewWorktree, A::OpenWorktree] {
        app.on_action(action, 120);
        assert_eq!(app.pending_actions, 0);
        assert_eq!(
            app.notice.as_ref().map(|n| n.body.as_str()),
            Some("New and open worktree actions start from the repo parent workspace.")
        );
        assert!(app.worktree.is_none());
    }
    serve.abort();
}

#[tokio::test]
async fn a_non_git_workspace_gets_an_unavailable_notice() {
    let (mut app, rpc_rx) = checkout_app("/home/user/plain");
    let (requests, _recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|req| {
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if argv.first().is_some_and(|p| p == "sh") {
            return ran(0, false, "/home/user", "");
        }
        ran(
            1,
            false,
            "",
            "fatal: not a git repository (or any of the parent directories): .git",
        )
    });
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, answers);
    app.on_action(A::NewWorktree, 120);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    let notice = app.notice.as_ref().expect("a notice");
    assert_eq!(notice.title, "Unavailable");
    assert_eq!(
        notice.body,
        "Worktree actions require a workspace inside a Git work tree"
    );
    serve.abort();
}

#[tokio::test]
async fn a_denied_exec_gets_an_unavailable_notice() {
    let (mut app, rpc_rx) = checkout_app(REPO);
    let (requests, _recorded) = mpsc::channel(64);
    let answers: Answers = Arc::new(|_| rpc_error(-32000, "denied"));
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, answers);
    app.on_action(A::NewWorktree, 120);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    let notice = app.notice.as_ref().expect("a notice");
    assert_eq!(notice.title, "Unavailable");
    assert_eq!(notice.body, "This core denied machine.exec");
    serve.abort();
}

#[tokio::test]
async fn the_context_menu_row_opens_the_same_overlay() {
    let (mut app, rpc_rx) = checkout_app(REPO);
    let (requests, _recorded) = mpsc::channel(64);
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, git_answers(|_| None));
    // The probe's checkout facts offer the menu items (issue #129).
    super::branch_probe_support::next_reply(&mut app).await;
    draw_to(&mut app, 120, 40);
    let hit = app.hit_map.workspaces[0].clone();
    app.context_menu_press((hit.rect.x, hit.rect.y));
    // Rename, Close, New worktree — the third item.
    app.menu_key(&press(Key::ArrowDown));
    app.menu_key(&press(Key::ArrowDown));
    app.menu_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await;
    assert!(matches!(app.worktree, Some(WorktreeOverlay::Create(_))));
    serve.abort();
}
