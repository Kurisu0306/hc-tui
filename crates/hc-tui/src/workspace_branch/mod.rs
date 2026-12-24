// Derived from herdr-app src/window.rs (`folder_info`, `recheck`, `busy`)
// (Apache-2.0).
//! The workspace branch fallback for cores without `repository_facts`
//! (official `hc`): the Herdr app's own folder probe. The rules here are
//! pure: which terminals are asked, the exact read-only command, how its
//! answer reads and when to ask again. The cadence tick and the sidebar
//! overlay live in `app/branch_probe.rs`, the per-machine worker in
//! `app/branch_probe_worker.rs`, the `machine.exec` call in
//! `app/branch_probe_wire.rs`. Wherever the core
//! advertises `repository_facts`, or a terminal carries its own
//! `repository`, the core's facts stay authoritative and nothing probes.

use hc_proto::hello::feature;
use hc_proto::terminal::Terminal;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a repo's answer stands before it is asked again with nothing
/// else changed (the Herdr app's `FOLDER_FALLBACK`).
pub(crate) const FALLBACK: Duration = Duration::from_secs(60);

/// The probe's first command (the second is [`ahead_behind_argv`]):
/// read-only, nothing written to the checkout. It prints the checkout's top folder, git directory, common git
/// directory, and the branch (`HEAD` when detached), matching the Herdr app's
/// `git rev-parse` worktree check. `--git-dir` tells a main checkout from a
/// linked worktree: their common dir alone does not.
pub(crate) fn argv(cwd: &str) -> Vec<String> {
    [
        "git",
        "-C",
        cwd,
        "rev-parse",
        "--path-format=absolute",
        "--show-toplevel",
        "--git-dir",
        "--git-common-dir",
        "--abbrev-ref",
        "HEAD",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// The second read-only command, asked only for a branch (not a detached
/// HEAD): how many commits `HEAD` is ahead of and behind its upstream, by
/// git's own `@{upstream}`. Ported from herdr's
/// `git rev-list --left-right --count <HEAD>...<upstream>` (herdr
/// `src/workspace/git/status.rs`, Apache-2.0).
pub(crate) fn ahead_behind_argv(cwd: &str) -> Vec<String> {
    [
        "git",
        "-C",
        cwd,
        "rev-list",
        "--left-right",
        "--count",
        "HEAD...@{upstream}",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Reads a finished `git rev-list --left-right --count`: `(ahead, behind)`
/// from exactly two whitespace-separated counts on a clean exit. Anything
/// else (no upstream, a failure, a timeout, other output) is `None`, never
/// `(0, 0)`.
pub(crate) fn parse_ahead_behind(
    code: i64,
    timed_out: bool,
    stdout: &str,
) -> Option<(usize, usize)> {
    if timed_out || code != 0 {
        return None;
    }
    let mut fields = stdout.split_whitespace();
    let ahead = fields.next()?.parse().ok()?;
    let behind = fields.next()?.parse().ok()?;
    fields.next().is_none().then_some((ahead, behind))
}

/// The folder asked about: the core's live folder of what runs there,
/// else the terminal's own cwd.
pub(crate) fn folder(term: &Terminal) -> Option<&str> {
    term.foreground
        .as_ref()
        .map(|fg| fg.cwd.as_str())
        .filter(|cwd| !cwd.is_empty())
        .or_else(|| Some(term.cwd.as_str()).filter(|cwd| !cwd.is_empty()))
}

/// Whether `cwd` is the machine's home folder. The Herdr app shows no
/// branch for a local terminal there (`folder_info`), so a home kept
/// under Git (dotfiles) does not label every new shell with its branch.
pub(crate) fn at_home(cwd: &str, home: &str) -> bool {
    cwd.trim_end_matches('/') == home.trim_end_matches('/')
}

/// A live terminal without the core's own repository observation. A
/// record that carries `repository` (a fork core, local or behind an
/// official one) is never probed.
pub(crate) fn eligible(term: &Terminal) -> bool {
    term.state == "live" && term.repository.is_none()
}

/// Whether the connected core leaves the branch to the client: a core
/// that advertises `repository_facts` turns the probe off entirely.
pub(crate) fn enabled(features: &[String]) -> bool {
    !features.iter().any(|f| f == feature::REPOSITORY_FACTS)
}

/// An agent working, or a program other than the shell in front (an
/// agent between turns isn't, even started from a shell). A finished
/// command or turn is when a checkout or commit can have moved the
/// branch.
pub(crate) fn busy(term: &Terminal) -> bool {
    if term.reported || term.status.is_some() || !term.records.is_empty() {
        return crate::project::effective_status(term)
            .is_some_and(|status| status.state == "working");
    }
    match (&term.foreground, term.pid) {
        (Some(fg), Some(shell)) => u32::try_from(fg.pid).ok() != Some(shell),
        _ => false,
    }
}

/// Worktree identity derived from `--show-toplevel`, `--git-dir` and
/// `--git-common-dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorktreeInfo {
    pub common_dir: String,
    pub repo_name: String,
    pub is_linked_worktree: bool,
}

/// What one probe said about a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    /// The branch; `None` when detached, not a repo, or on any failure.
    pub branch: Option<String>,
    /// A repo, or git couldn't say: worth the fallback re-ask. Only git's
    /// own "not a git repository" clears it.
    pub repo: bool,
    /// Present when `--git-common-dir` parsed cleanly.
    pub worktree: Option<WorktreeInfo>,
    /// `(ahead, behind)` of the branch against its upstream; `None` when
    /// unknown (detached, no upstream, any failure), distinct from `(0, 0)`.
    pub ahead_behind: Option<(usize, usize)>,
}

impl Answer {
    /// A failure that may pass (a timeout, a dropped connection): blank,
    /// asked again on the fallback.
    pub(crate) const UNKNOWN: Answer = Answer {
        branch: None,
        repo: true,
        worktree: None,
        ahead_behind: None,
    };
    /// Nothing more to learn here (no repo, exec denied or not offered):
    /// blank, never re-asked on the fallback.
    pub(crate) const NONE: Answer = Answer {
        branch: None,
        repo: false,
        worktree: None,
        ahead_behind: None,
    };
}

/// Repository display name from `--git-common-dir` (matches herdr-app's `repoName`).
fn repo_name_from_common_dir(common: &str) -> String {
    fn base(path: &str) -> &str {
        path.rsplit('/').next().unwrap_or(path)
    }
    let trimmed = common.trim_end_matches('/');
    if let Some(prefix) = trimmed.strip_suffix("/.git") {
        return base(prefix).to_owned();
    }
    let own = base(trimmed);
    if own == ".bare" {
        let parent = trimmed.strip_suffix("/.bare").unwrap_or(trimmed);
        return base(parent).to_owned();
    }
    own.strip_suffix(".git").unwrap_or(own).to_owned()
}

/// Reads a finished `git rev-parse`: exit code, whether it was stopped
/// for time, its stdout and stderr. Stderr only tells "no repo" from
/// other failures; neither stream is kept or shown.
pub(crate) fn parse(code: i64, timed_out: bool, stdout: &str, stderr: &str) -> Answer {
    if timed_out {
        return Answer::UNKNOWN;
    }
    if code != 0 {
        let no_repo = stderr.to_lowercase().contains("not a git repository");
        return if no_repo {
            Answer::NONE
        } else {
            Answer::UNKNOWN
        };
    }
    let lines: Vec<&str> = stdout.lines().collect();
    let [top, git_dir, common, head] = lines.as_slice() else {
        return Answer::UNKNOWN;
    };
    let head = head.trim();
    let worktree = (!common.is_empty() && !top.is_empty() && !git_dir.is_empty()).then(|| {
        WorktreeInfo {
            // A main checkout's git dir is the common dir. A linked
            // worktree's is `<common>/worktrees/<name>`. The folder's
            // `.git` suffix alone reads submodule and
            // `--separate-git-dir` checkouts as linked.
            is_linked_worktree: *git_dir != *common,
            repo_name: crate::sidebar::clean(&repo_name_from_common_dir(common)),
            common_dir: (*common).to_owned(),
        }
    });
    Answer {
        branch: (head != "HEAD" && !head.is_empty()).then(|| head.to_owned()),
        repo: true,
        worktree,
        ahead_behind: None,
    }
}

/// The last time a terminal's folder was asked about.
#[derive(Debug, Clone)]
pub(crate) struct Check {
    /// The folder asked about.
    pub cwd: String,
    /// Whether it was busy then, and since (updated on every tick).
    pub busy: bool,
    /// Its `turn` then, and since (updated on every tick).
    pub turn: u64,
    /// When the ask was queued: the fallback counts from it.
    pub at: Instant,
    /// The last answer said repo, or couldn't say.
    pub repo: bool,
}

/// Whether to ask a terminal's folder again: only when the answer could
/// have changed. It moved, a command or an agent's turn just ended there
/// (a checkout, a commit), or a repo's fallback is due. `(busy, turn)` is
/// the terminal now.
pub(crate) fn recheck(
    last: Option<&Check>,
    cwd: &str,
    (busy, turn): (bool, u64),
    now: Instant,
) -> bool {
    let Some(last) = last else {
        return true;
    };
    last.cwd != cwd
        || (last.busy && !busy)
        || turn > last.turn
        || (last.repo && now.saturating_duration_since(last.at) >= FALLBACK)
}

/// The soonest fallback re-ask across the checks, `None` when no repo
/// waits on one.
pub(crate) fn next_due(checks: &HashMap<String, Check>) -> Option<Instant> {
    checks
        .values()
        .filter(|check| check.repo)
        .map(|check| check.at + FALLBACK)
        .min()
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
