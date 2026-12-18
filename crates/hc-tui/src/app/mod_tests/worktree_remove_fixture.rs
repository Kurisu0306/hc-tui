//! Shared fixtures for the remove worktree action's fake-`hc` tests (issue #129).
use super::branch_probe_support::{Answers, publish, ran};
use super::waiting::waiting_app;
use super::worktree::settle;
use super::*;
use crate::chrome::worktree::WorktreeOverlay;
use crate::input::KeybindAction as A;
use crate::sidebar::fixture::term;
use crate::testcore;
use hc_vt::{Action, Key, Mods};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::mpsc;

pub(super) const REPO: &str = "/home/user/acme-shop";
pub(super) const LINKED: &str = "/home/user/.herdr/worktrees/acme-shop/feat-x";
pub(super) const GIT_DIR: &str = "/home/user/acme-shop/.git/worktrees/feat-x";

pub(super) fn press(key: Key) -> input::TerminalKey {
    term_key(key, Mods::NONE, Action::Press)
}

/// A linked-worktree workspace (t2) beside its main checkout (t1), the
/// focus on the linked one. Labels give the close membership check a
/// structure it can verify.
pub(super) fn linked_app() -> (App, mpsc::Receiver<testcore::FakeCore>) {
    let (mut app, rpc_rx) = waiting_app();
    let mut main_t = term("t1");
    main_t.cwd = REPO.into();
    main_t.labels.insert("herdr.space".into(), "space-a".into());
    main_t.labels.insert("herdr.tab".into(), "tab-a".into());
    let mut linked_t = term("t2");
    linked_t.cwd = LINKED.into();
    linked_t.created_ms = 7;
    linked_t
        .labels
        .insert("herdr.space".into(), "space-b".into());
    linked_t.labels.insert("herdr.tab".into(), "tab-b".into());
    publish(&mut app, vec![main_t, linked_t], &[]);
    app.view.core.as_mut().unwrap().id = "core-fake-1".into();
    // A broken directory config must not block remove — the removal
    // never uses the worktrees root (herdr-app resolves it for new
    // only).
    app.shell.worktree_directory = "not-absolute".into();
    app.focused = Some("t2".into());
    app.refresh_projection();
    (app, rpc_rx)
}

/// The remove flow's git answers: linked rev-parse facts, the home, a
/// status answer per call (`status` returns the nth call's output), a
/// worktree list, and the submodule walk. `remove_force` records whether
/// the removal carried --force.
pub(super) struct RemoveAnswers {
    pub(super) status: Vec<String>,
    pub(super) status_calls: AtomicUsize,
    pub(super) list: String,
    /// The list answer from the second call on (the confirm's re-check):
    /// the checkout got locked while the confirmation was open.
    pub(super) list_later: Option<String>,
    pub(super) list_calls: AtomicUsize,
    pub(super) submodule_config: Option<String>,
    /// The config answer from the second call on: a submodule appeared
    /// while the confirmation was open.
    pub(super) config_later: Option<String>,
    pub(super) config_calls: AtomicUsize,
    /// A failing config read: `(exit code, truncated, stderr)`.
    pub(super) config_failure: Option<(i64, bool, &'static str)>,
    /// The prepare step resolves the folder to the main checkout, while
    /// the branch probe saw a linked one.
    pub(super) prepare_sees_main: bool,
    pub(super) unpushed: bool,
    /// What a submodule's own `git status` prints (asked with
    /// `--work-tree`, apart from the checkout's status calls).
    pub(super) submodule_status: String,
}

impl RemoveAnswers {
    pub(super) fn new() -> Self {
        Self {
            status: vec![String::new()],
            status_calls: AtomicUsize::new(0),
            list: format!(
                "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\nworktree {LINKED}\nHEAD def\nbranch refs/heads/feat-x\n\n"
            ),
            list_later: None,
            list_calls: AtomicUsize::new(0),
            submodule_config: None,
            config_later: None,
            config_calls: AtomicUsize::new(0),
            config_failure: None,
            prepare_sees_main: false,
            unpushed: false,
            submodule_status: String::new(),
        }
    }

    pub(super) fn answer(&self, req: &Value) -> Result<Value, Value> {
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let has = |s: &str| argv.iter().any(|a| a == s);
        if argv.first().is_some_and(|p| p == "sh") {
            return ran(0, false, "/home/user", "");
        }
        if has("status") && has("--work-tree") {
            return ran(0, false, &self.submodule_status, "");
        }
        if has("status") {
            let n = self.status_calls.fetch_add(1, Ordering::SeqCst);
            let out = self
                .status
                .get(n)
                .or_else(|| self.status.last())
                .cloned()
                .unwrap_or_default();
            return ran(0, false, &out, "");
        }
        if has("list") {
            let n = self.list_calls.fetch_add(1, Ordering::SeqCst);
            let list = match &self.list_later {
                Some(later) if n > 0 => later,
                _ => &self.list,
            };
            return ran(0, false, list, "");
        }
        if has("--absolute-git-dir") {
            return ran(0, false, &format!("{GIT_DIR}\n"), "");
        }
        if has("config") {
            let n = self.config_calls.fetch_add(1, Ordering::SeqCst);
            if let Some((code, truncated, stderr)) = self.config_failure {
                let mut answer = ran(code, false, "", stderr);
                if let Ok(value) = &mut answer {
                    value["truncated"] = json!(truncated);
                }
                return answer;
            }
            let records = match &self.config_later {
                Some(later) if n > 0 => Some(later),
                _ => self.submodule_config.as_ref(),
            };
            return match records {
                Some(records) => ran(0, false, records, ""),
                None => ran(1, false, "", ""),
            };
        }
        if has("ls-tree") {
            return ran(0, false, "", "");
        }
        if has("rev-list") {
            return ran(0, false, if self.unpushed { "def\n" } else { "" }, "");
        }
        if has("rev-parse") && has("--git-dir") && !has("--show-toplevel") {
            return ran(0, false, ".git/modules/sub\n", "");
        }
        if has("remove") {
            return ran(0, false, "", "");
        }
        if has("rev-parse") {
            let cwd = argv.get(2).cloned().unwrap_or_default();
            if self.prepare_sees_main && !has("--abbrev-ref") {
                return ran(0, false, &format!("{REPO}\n{REPO}/.git\n{REPO}/.git\n"), "");
            }
            if cwd == LINKED {
                return ran(
                    0,
                    false,
                    &format!("{LINKED}\n{REPO}/.git/worktrees/feat-x\n{REPO}/.git\nfeat-x\n"),
                    "",
                );
            }
            return ran(
                0,
                false,
                &format!("{REPO}\n{REPO}/.git\n{REPO}/.git\nmain\n"),
                "",
            );
        }
        ran(0, false, "", "")
    }
}

/// The shared serve answers: the remove git flow plus the close/creation
/// store calls.
pub(super) fn serve_answers(state: Arc<RemoveAnswers>) -> Answers {
    Arc::new(move |req| match req["method"].as_str() {
        Some("terminal.get") => {
            let mut terminal = testcore::minimal_terminal();
            terminal["address"] = req["params"]["terminal"].clone();
            terminal["created_ms"] = json!(7);
            terminal["cwd"] = json!(LINKED);
            terminal["labels"] = json!({"herdr.space": "space-b", "herdr.tab": "tab-b"});
            Ok(terminal)
        }
        Some("terminal.kill") => {
            let mut terminal = testcore::minimal_terminal();
            terminal["address"] = req["params"]["terminal"].clone();
            terminal["created_ms"] = json!(7);
            Ok(terminal)
        }
        Some("doc.set") => Ok(json!({"version": 2})),
        _ => state.answer(req),
    })
}

/// Open the remove confirmation through the keybind. The probe's
/// checkout facts must land first: the linked-only gate reads them.
pub(super) async fn open_remove(app: &mut App) {
    super::branch_probe_support::next_reply(app).await;
    super::branch_probe_support::next_reply(app).await;
    app.on_action(A::RemoveWorktree, 120);
    assert_eq!(app.pending_actions, 1);
    settle(app).await;
    assert!(matches!(app.worktree, Some(WorktreeOverlay::Remove(_))));
    // Enter only confirms what a frame showed in full.
    draw_to(app, 120, 40);
}

/// Publish the view without the linked terminal — its program exited.
/// The core id is set before the reconcile: the publish-driven tick
/// submits the git removal under it.
pub(super) fn exit_linked(app: &mut App) {
    let mut main_t = term("t1");
    main_t.cwd = REPO.into();
    main_t.labels.insert("herdr.space".into(), "space-a".into());
    main_t.labels.insert("herdr.tab".into(), "tab-a".into());
    app.view = crate::sidebar::fixture::view(
        vec![main_t],
        vec![crate::sidebar::fixture::machine("host-a", "connected")],
    );
    app.view.core.as_mut().unwrap().id = "core-fake-1".into();
    app.reconcile_published_view();
}

/// The terminals the recorded requests killed.
pub(super) fn kills(recorded: &mut mpsc::Receiver<Value>) -> usize {
    let mut kills = 0;
    while let Ok(req) = recorded.try_recv() {
        if req["method"] == "terminal.kill" {
            kills += 1;
        }
    }
    kills
}
