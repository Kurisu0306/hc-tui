//! The worktree actions' git sequences (issue #129): read-only prepare
//! facts and `git worktree add`, every command one `machine.exec` on the
//! workspace's machine (`on` unset for the connected core's own). The
//! command shapes follow herdr `src/worktree.rs` and herdr-app
//! `defaults/mods/worktree/main.js` (Apache-2.0); hc-tui runs them
//! through the core instead of a local server.

use super::{Outcome, RemoveConsent, WorktreeKind, WorktreePrep};
use crate::selection::base64_decode;
use crate::worktree;
use hc_proto::client::{CallError, Client};
use hc_proto::jsonrpc::error_kind;
use serde_json::json;
use std::time::Duration;

/// Read-only probes stay bound like the branch probe's; a checkout can
/// take a while on a big repo, so the mutation borrows the protocol
/// call-timeout scale (herdr-app allows 600 s; 120 s matches `PutImage`).
pub(super) const READ: Duration = Duration::from_secs(5);
const MUTATE: Duration = Duration::from_secs(120);

/// One finished `machine.exec`.
pub(super) struct Ran {
    code: i64,
    timed_out: bool,
    /// The core cut the output at its cap: a safety check cannot read
    /// what it did not get.
    truncated: bool,
    /// A stream was not valid base64.
    malformed: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Ran {
    pub(super) fn ok(&self) -> bool {
        matches!(self.exit(), Ok(0))
    }

    /// The exit code, or why the answer cannot be trusted. A safety check
    /// reads codes through this so a timeout, a cut stream or garbage
    /// never looks like "nothing found".
    pub(super) fn exit(&self) -> Result<i64, String> {
        if self.timed_out {
            Err("git timed out".into())
        } else if self.truncated {
            Err("git output was truncated".into())
        } else if self.malformed {
            Err("git output was unreadable".into())
        } else {
            Ok(self.code)
        }
    }

    /// Git's own diagnostic, else the fallback (herdr `run_worktree_command`).
    pub(super) fn error(&self, fallback: &str) -> String {
        if let Err(untrusted) = self.exit() {
            return untrusted;
        }
        let stderr = self.stderr.trim();
        let stdout = self.stdout.trim();
        if !stderr.is_empty() {
            stderr.to_owned()
        } else if !stdout.is_empty() {
            stdout.to_owned()
        } else {
            fallback.to_owned()
        }
    }
}

/// The exec text streams arrive base64, lossy like the branch probe's.
/// `None` when the stream is missing or not base64.
fn text(value: &serde_json::Value) -> Option<String> {
    value
        .as_str()
        .and_then(base64_decode)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// A refusal that holds for the whole call: the core does not offer
/// exec or denies it. Anything else is the machine's momentary state
/// (a missing program, say) and reads as its own error text.
fn is_capability_error(error: &CallError) -> bool {
    match error {
        CallError::Unsupported { .. } => true,
        CallError::Rpc(rpc) => {
            rpc.is_kind(error_kind::DENIED) || rpc.is_kind(error_kind::UNKNOWN_METHOD)
        }
        _ => false,
    }
}

fn exec_error(error: CallError) -> String {
    match error {
        CallError::Unsupported { .. } => "This core does not offer machine.exec".into(),
        CallError::Rpc(rpc) if rpc.is_kind(error_kind::DENIED) => {
            "This core denied machine.exec".into()
        }
        CallError::Rpc(rpc) if rpc.is_kind(error_kind::UNKNOWN_METHOD) => {
            "This core does not offer machine.exec".into()
        }
        other => other.to_string(),
    }
}

pub(super) struct Git<'a> {
    conn: &'a Client,
    machine: &'a Option<String>,
}

impl Git<'_> {
    pub(super) async fn run(&self, argv: &[String], timeout: Duration) -> Result<Ran, String> {
        self.try_run(argv, timeout).await.map_err(exec_error)
    }

    /// `run` with the call error kept, for a caller that treats some
    /// failures as "try the next way".
    async fn try_run(&self, argv: &[String], timeout: Duration) -> Result<Ran, CallError> {
        let params = json!({
            "argv": argv,
            "on": self.machine,
            "timeout": timeout.as_secs_f64(),
        });
        let result = self
            .conn
            .call_timeout("machine.exec", Some(params), timeout)
            .await?;
        let (stdout, stderr) = (text(&result["stdout"]), text(&result["stderr"]));
        Ok(Ran {
            code: result["code"].as_i64().unwrap_or(-1),
            timed_out: result["timed_out"].as_bool().unwrap_or(false),
            truncated: result["truncated"].as_bool().unwrap_or(false),
            malformed: stdout.is_none() || stderr.is_none(),
            stdout: stdout.unwrap_or_default(),
            stderr: stderr.unwrap_or_default(),
        })
    }
}

/// The machine's home: this client's when the core runs here and the
/// caller knows it, else probed (herdr-app `init`, waiting_wire
/// `home_of`). Windows machines have no `sh`; fall back to PowerShell
/// like herdr-app.
async fn home_of(git: &Git<'_>, known: Option<&str>) -> Result<String, String> {
    if git.machine.is_none()
        && let Some(home) = known.filter(|home| !home.is_empty())
    {
        return Ok(home.to_owned());
    }
    let probes: &[&[&str]] = &[
        &["sh", "-c", "printf %s \"$HOME\""],
        &[
            "powershell.exe",
            "-NoProfile",
            "-Command",
            "[Console]::Write($HOME)",
        ],
    ];
    for probe in probes {
        let argv: Vec<String> = probe.iter().map(|part| part.to_string()).collect();
        match git.try_run(&argv, READ).await {
            Ok(ran) => {
                let home = ran.stdout.trim().to_owned();
                if ran.ok() && !home.is_empty() {
                    return Ok(home);
                }
            }
            // The core cannot run anything: no probe will help.
            Err(error) if is_capability_error(&error) => return Err(exec_error(error)),
            // The shell did not start (no `sh` on a Windows machine):
            // herdr-app tries PowerShell next.
            Err(_) => {}
        }
    }
    Err("Could not find the machine's home folder".into())
}

/// A Windows drive prefix (`C:/`), anchored at the start.
fn has_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/'
}

/// The configured worktrees root, expanded and validated (herdr-app
/// `root`): a non-empty absolute path or `~/…`, no trailing separator.
fn resolve_directory(directory: &str, home: &str) -> Result<String, String> {
    if directory.trim().is_empty() {
        return Err("worktrees.directory must be a non-empty path".into());
    }
    let path = worktree::expand_tilde(directory, home);
    if !path.starts_with('/') && !has_drive_prefix(&path) {
        return Err("worktrees.directory must be an absolute path or start with ~/".into());
    }
    Ok(path.trim_end_matches('/').to_owned())
}

/// The read-only facts the overlays open with. `New` needs the repo and
/// the directory; `Open` also lists the checkouts; `Remove` adds the
/// dirty/locked/unpushed-submodule safety checks (herdr-app).
pub(super) async fn prepare(
    conn: &Client,
    machine: &Option<String>,
    folder: &str,
    directory: &str,
    known_home: Option<&str>,
    kind: WorktreeKind,
    workspace_id: &str,
) -> Result<Outcome, String> {
    let git = Git { conn, machine };
    let rev = git.run(&worktree::rev_parse_argv(folder), READ).await?;
    if !rev.ok() {
        if rev.stderr.to_lowercase().contains("not a git repository") {
            return Err("Worktree actions require a workspace inside a Git work tree".into());
        }
        return Err(rev.error("git rev-parse failed"));
    }
    let mut lines = rev.stdout.lines();
    let top = lines.next().unwrap_or_default();
    let git_dir = lines.next().unwrap_or_default();
    let common = lines.next().unwrap_or_default();
    if top.is_empty() || git_dir.is_empty() || common.is_empty() {
        return Err("git rev-parse failed".into());
    }
    let facts = worktree::repo_facts(top, git_dir, common);
    // The UI gates remove on the workspace's probed checkout, which can
    // be another pane than the folder resolved here: re-check against the
    // checkout this call actually found, so the main checkout is never
    // the removal target.
    if kind == WorktreeKind::Remove && !facts.linked {
        return Err("This workspace is not a linked worktree checkout.".into());
    }
    // Only `New` resolves the directory root (herdr-app): open and
    // remove never use it and must not fail on a broken directory
    // config or an unresolvable remote home.
    let directory = if kind == WorktreeKind::New {
        // An absolute root needs no home: skip the probe (herdr-app
        // asks for it only to expand `~`).
        let home = if directory.trim_start().starts_with('~') {
            home_of(&git, known_home).await?
        } else {
            String::new()
        };
        resolve_directory(directory, &home)?
    } else {
        String::new()
    };
    let mut prep = WorktreePrep {
        kind,
        facts,
        directory,
        entries: Vec::new(),
        dirty: false,
        locked: None,
        unpushed: Vec::new(),
        submodules: 0,
    };
    match kind {
        WorktreeKind::New => {}
        WorktreeKind::Open => {
            let list = git
                .run(&worktree::worktree_list_argv(&prep.facts.main), READ)
                .await?;
            if !list.ok() {
                return Err(list.error("git worktree list failed"));
            }
            prep.entries = worktree::parse_worktree_list(&list.stdout);
        }
        // The remove safety checks: dirty status, the lock, and
        // submodule commits that exist nowhere else (herdr-app).
        WorktreeKind::Remove => {
            let status = git
                .run(&worktree::status_argv(&prep.facts.top), READ)
                .await?;
            if !status.ok() {
                return Err(status.error("git status failed"));
            }
            prep.dirty = !status.stdout.trim().is_empty();
            let list = git
                .run(&worktree::worktree_list_argv(&prep.facts.main), READ)
                .await?;
            if !list.ok() {
                return Err(list.error("git worktree list failed"));
            }
            prep.locked = worktree::registered_checkout(&list.stdout, &prep.facts.top)?.locked;
            let report =
                super::worktree_submodules::check_submodules(&git, &prep.facts.top).await?;
            // A submodule's own files go with the checkout like any
            // other file the status shows.
            prep.dirty |= !report.dirty.is_empty();
            prep.submodules = report.count;
            prep.unpushed = report.unpushed;
        }
    }
    Ok(Outcome::WorktreePrepared {
        core: conn.core().id.clone(),
        workspace_id: workspace_id.to_owned(),
        prep: Box::new(prep),
    })
}

/// `git worktree add`: an existing local branch is checked out, a new
/// one starts from `HEAD` (herdr `run_worktree_add_command`).
pub(super) async fn add(
    conn: &Client,
    machine: &Option<String>,
    repo_root: &str,
    path: &str,
    branch: &str,
) -> Result<Outcome, String> {
    worktree::validate_branch(branch)?;
    let git = Git { conn, machine };
    let show = git
        .run(&worktree::show_ref_argv(repo_root, branch), READ)
        .await?;
    if show.timed_out {
        return Err(show.error("git show-ref failed"));
    }
    let argv = match show.code {
        0 => worktree::add_existing_branch_argv(repo_root, path, branch),
        1 => worktree::add_new_branch_argv(repo_root, path, branch, "HEAD"),
        _ => return Err(show.error("git show-ref failed")),
    };
    let ran = git.run(&argv, MUTATE).await?;
    if !ran.ok() {
        return Err(ran.error("git worktree add failed"));
    }
    Ok(Outcome::WorktreeAdded {
        core: conn.core().id.clone(),
        path: path.to_owned(),
        machine: machine.clone(),
    })
}

/// What the safety re-checks found.
enum Recheck {
    /// Nothing new; `mods` counts the checkout's submodules.
    Clear { mods: usize },
    /// Risk appeared since the overlay opened.
    Changed(Outcome),
}

/// herdr-app's re-checks before any destructive step: the checkout must
/// still be a tracked, unlocked worktree, and risk that appeared since
/// the overlay opened asks for consent again.
async fn recheck(
    git: &Git<'_>,
    core: &str,
    repo_root: &str,
    path: &str,
    consent: &RemoveConsent,
) -> Result<Recheck, String> {
    let list = git
        .run(&worktree::worktree_list_argv(repo_root), READ)
        .await?;
    if !list.ok() {
        return Err(list.error("git worktree list failed"));
    }
    // A checkout that vanished or went prunable is not a removal target;
    // refuse before anything closes.
    if let Some(lock) = worktree::registered_checkout(&list.stdout, path)?.locked {
        return Err(worktree::locked_message(&lock));
    }
    let status = git.run(&worktree::status_argv(path), READ).await?;
    if !status.ok() {
        return Err(status.error("git status failed"));
    }
    let report = super::worktree_submodules::check_submodules(git, path).await?;
    let dirty = !status.stdout.trim().is_empty() || !report.dirty.is_empty();
    let (mods, unpushed) = (report.count, report.unpushed);
    let changed = (dirty && !consent.dirty)
        || unpushed.iter().any(|name| !consent.unpushed.contains(name))
        || mods > consent.submodules;
    if changed {
        return Ok(Recheck::Changed(Outcome::WorktreeRemoveChanged {
            core: core.to_owned(),
            dirty,
            unpushed,
            submodules: mods,
        }));
    }
    Ok(Recheck::Clear { mods })
}

/// The re-checks alone, run on the confirm before the space's terminals
/// close (herdr-app closes only after they pass).
pub(super) async fn check_remove(
    conn: &Client,
    machine: &Option<String>,
    repo_root: &str,
    path: &str,
    consent: &RemoveConsent,
) -> Result<Outcome, String> {
    let git = Git { conn, machine };
    let core = &conn.core().id;
    Ok(match recheck(&git, core, repo_root, path, consent).await? {
        Recheck::Clear { .. } => Outcome::WorktreeRemoveChecked { core: core.clone() },
        Recheck::Changed(outcome) => outcome,
    })
}

/// `git worktree remove`, re-checked once more after the terminals
/// exited (a program may write while it stops): the removal forces only
/// what the consent covers. The caller closes the space's terminals and
/// waits for them to exit before submitting this.
pub(super) async fn remove(
    conn: &Client,
    machine: &Option<String>,
    repo_root: &str,
    path: &str,
    force: bool,
    consent: &RemoveConsent,
) -> Result<Outcome, String> {
    let git = Git { conn, machine };
    let core = &conn.core().id;
    let mods = match recheck(&git, core, repo_root, path, consent).await? {
        Recheck::Clear { mods } => mods,
        Recheck::Changed(outcome) => return Ok(outcome),
    };
    // git refuses a dirty checkout or one with submodules unless forced;
    // the overlay already showed what is at risk (`force` covers a dirty
    // checkout: the re-check passes dirty only when it was dirty at open;
    // the submodule count never grew past the one the overlay warned of).
    let force = force || mods > 0;
    let ran = git
        .run(&worktree::remove_argv(repo_root, path, force), MUTATE)
        .await?;
    if !ran.ok() {
        return Err(ran.error("git worktree remove failed"));
    }
    Ok(Outcome::WorktreeRemoved {
        core: conn.core().id.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_expands_tilde_and_rejects_relative_paths() {
        assert_eq!(
            resolve_directory("~/.herdr/worktrees", "/home/user").unwrap(),
            "/home/user/.herdr/worktrees"
        );
        assert_eq!(
            resolve_directory("/tmp/worktrees/", "/home/user").unwrap(),
            "/tmp/worktrees"
        );
        assert!(resolve_directory("relative/path", "/home/user").is_err());
        assert!(resolve_directory("  ", "/home/user").is_err());
    }

    #[test]
    fn a_drive_prefix_must_start_the_path() {
        assert_eq!(
            resolve_directory("C:\\worktrees\\", "").unwrap(),
            "C:/worktrees"
        );
        assert!(resolve_directory("relative/C:/x", "/home/user").is_err());
        assert!(resolve_directory("a:b", "/home/user").is_err());
    }

    fn ran_with(code: i64) -> Ran {
        Ran {
            code,
            timed_out: false,
            truncated: false,
            malformed: false,
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    /// A safety check reads exit codes through `exit`, so a timeout, a
    /// cut stream or garbage never passes as "nothing found".
    #[test]
    fn exit_distrusts_timeouts_cut_streams_and_garbage() {
        assert_eq!(ran_with(1).exit(), Ok(1));
        assert!(ran_with(0).ok());
        for untrusted in [
            Ran {
                timed_out: true,
                ..ran_with(0)
            },
            Ran {
                truncated: true,
                ..ran_with(0)
            },
            Ran {
                malformed: true,
                ..ran_with(0)
            },
        ] {
            assert!(untrusted.exit().is_err());
            assert!(!untrusted.ok(), "an untrusted answer is never a success");
        }
        assert_eq!(
            Ran {
                truncated: true,
                ..ran_with(0)
            }
            .error("fallback"),
            "git output was truncated"
        );
    }

    #[test]
    fn ran_error_prefers_stderr_then_stdout_then_fallback() {
        let ran = Ran {
            code: 1,
            stdout: "out".into(),
            stderr: "err".into(),
            ..ran_with(1)
        };
        assert_eq!(ran.error("fallback"), "err");
        let ran = Ran {
            stderr: String::new(),
            ..ran
        };
        assert_eq!(ran.error("fallback"), "out");
        let ran = Ran {
            stdout: String::new(),
            ..ran
        };
        assert_eq!(ran.error("fallback"), "fallback");
        let ran = Ran {
            timed_out: true,
            ..ran
        };
        assert_eq!(ran.error("fallback"), "git timed out");
    }
}
