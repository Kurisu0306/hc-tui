//! Client-side repository facts for cores that supply none.
//!
//! A core with the `repository_facts` feature attaches a `repository`
//! object to every terminal record, and the sidebar draws its branch,
//! divergence and repository label from that. The official core has no
//! such feature, so those rows stay blank. For a record that carries no
//! facts of its own, hc-tui asks the terminal's own machine — through the
//! core's `machine.exec`, never by touching paths on the viewer — and
//! builds the same `RepositoryFacts` from the answer. Everything
//! downstream (labels, tokens, menus) reads the one model.
//!
//! This module is the pure half: which directory a record is probed in,
//! the script, and the parse. `app/git_probe.rs` owns the worker.

use hc_proto::terminal::{AheadBehind, Checkout, RepositoryFacts, Terminal};

/// Where one probe runs: a machine (`None` is the local core) and a
/// directory on it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Key {
    pub machine: Option<String>,
    pub cwd: String,
}

/// The directory a live record without origin facts is probed in: the
/// foreground program's, else the launch directory — the same choice an
/// origin core makes for `RepositoryFacts.cwd`. `None` for a record the
/// origin already describes, a finished one, or one with no directory.
pub(crate) fn key_of(term: &Terminal) -> Option<Key> {
    if term.repository.is_some() || term.state != "live" {
        return None;
    }
    let cwd = term
        .foreground
        .as_ref()
        .map(|foreground| foreground.cwd.as_str())
        .filter(|cwd| !cwd.is_empty())
        .unwrap_or(term.cwd.as_str());
    (!cwd.is_empty()).then(|| Key {
        machine: crate::project::machine_of(&term.address).map(str::to_owned),
        cwd: cwd.to_owned(),
    })
}

/// Exit status the script uses for "this directory is in no repository".
pub(crate) const NOT_A_REPOSITORY: i32 = 3;

/// One POSIX `sh` script, run with the probed directory as its cwd. It
/// only reads: no fetch, no index refresh (`GIT_OPTIONAL_LOCKS=0` is set
/// by the caller). Divergence is skipped for partial clones, where
/// counting could fetch missing objects.
pub(crate) const SCRIPT: &str = r#"gd=$(git rev-parse --absolute-git-dir 2>/dev/null) || exit 3
cm=$(git rev-parse --git-common-dir 2>/dev/null) && cm=$(cd "$cm" 2>/dev/null && pwd -P)
top=$(git rev-parse --show-toplevel 2>/dev/null)
bare=$(git rev-parse --is-bare-repository 2>/dev/null)
br=$(git symbolic-ref --quiet --short HEAD 2>/dev/null)
pr=$(git config --get-regexp '^(remote\..*\.promisor|remote\..*\.partialclonefilter|extensions\.partialclone)$' 2>/dev/null | head -n 1)
ab=
if [ -z "$pr" ] && [ -n "$br" ]; then ab=$(git rev-list --left-right --count 'HEAD...@{upstream}' 2>/dev/null); fi
printf 'gitdir=%s\ncommon=%s\ntop=%s\nbare=%s\nbranch=%s\nab=%s\n' "$gd" "$cm" "$top" "$bare" "$br" "$ab"
"#;

fn basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// The repository's display name from its common directory: the folder
/// holding `.git`, or a bare repository's own folder without `.git`.
fn repo_name(common: &str) -> &str {
    let common = common.trim_end_matches('/');
    match common.strip_suffix("/.git") {
        Some(root) => basename(root),
        None => {
            let name = basename(common);
            name.strip_suffix(".git")
                .filter(|n| !n.is_empty())
                .unwrap_or(name)
        }
    }
}

/// Facts from the script's output. `None` when the output is not the
/// script's (a failed or truncated run): the caller keeps what it had.
pub(crate) fn parse(stdout: &str, core_id: &str, cwd: &str) -> Option<RepositoryFacts> {
    let field = |name: &str| {
        stdout
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            .map(str::trim)
    };
    let gitdir = field("gitdir").filter(|v| !v.is_empty())?;
    // A common dir that could not be resolved still identifies the
    // repository for a plain checkout: it is the git dir itself.
    let common = field("common").filter(|v| !v.is_empty()).unwrap_or(gitdir);
    let top = field("top").filter(|v| !v.is_empty());
    let is_bare = field("bare") == Some("true");
    let is_linked_worktree = gitdir.trim_end_matches('/') != common.trim_end_matches('/');
    let repo = repo_name(common);
    let checkout_name = top.map(basename).unwrap_or(repo);
    let ahead_behind = field("ab").and_then(|counts| {
        let mut parts = counts.split_whitespace();
        let ahead = parts.next()?.parse().ok()?;
        let behind = parts.next()?.parse().ok()?;
        parts
            .next()
            .is_none()
            .then_some(AheadBehind { ahead, behind })
    });
    Some(RepositoryFacts {
        core_id: core_id.to_owned(),
        cwd: cwd.to_owned(),
        state: "ready".into(),
        // A linked worktree is named for its own folder; the main
        // checkout for the repository.
        auto_label: Some(
            if is_linked_worktree {
                checkout_name
            } else {
                repo
            }
            .to_owned(),
        ),
        checkout: Some(Checkout {
            repository_key: common.to_owned(),
            checkout_key: top.unwrap_or(gitdir).to_owned(),
            repo_name: repo.to_owned(),
            checkout_name: checkout_name.to_owned(),
            repo_root: top.unwrap_or(common).to_owned(),
            is_linked_worktree,
            is_bare,
        }),
        branch: field("branch").filter(|v| !v.is_empty()).map(str::to_owned),
        ahead_behind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::fixture::term;

    const MAIN: &str = "gitdir=/src/acme/.git\ncommon=/src/acme/.git\ntop=/src/acme\nbare=false\nbranch=main\nab=2\t1\n";

    #[test]
    fn a_main_checkout_reports_branch_divergence_and_the_repository_label() {
        let facts = parse(MAIN, "core-a", "/src/acme/web").unwrap();
        assert_eq!(facts.state, "ready");
        assert_eq!(facts.core_id, "core-a");
        assert_eq!(facts.cwd, "/src/acme/web");
        assert_eq!(facts.branch.as_deref(), Some("main"));
        assert_eq!(
            facts.ahead_behind,
            Some(AheadBehind {
                ahead: 2,
                behind: 1
            })
        );
        assert_eq!(facts.auto_label.as_deref(), Some("acme"));
        let checkout = facts.checkout.unwrap();
        assert_eq!(checkout.repository_key, "/src/acme/.git");
        assert_eq!(checkout.checkout_key, "/src/acme");
        assert_eq!(checkout.repo_root, "/src/acme");
        assert_eq!(checkout.repo_name, "acme");
        assert!(!checkout.is_linked_worktree && !checkout.is_bare);
    }

    #[test]
    fn a_linked_worktree_shares_the_repository_and_keeps_its_own_checkout() {
        let out = "gitdir=/src/acme/.git/worktrees/fix\ncommon=/src/acme/.git\ntop=/wt/fix\nbare=false\nbranch=fix\nab=\n";
        let facts = parse(out, "core-a", "/wt/fix").unwrap();
        assert_eq!(facts.auto_label.as_deref(), Some("fix"));
        assert_eq!(facts.ahead_behind, None, "no upstream is unknown, not zero");
        let checkout = facts.checkout.unwrap();
        assert!(checkout.is_linked_worktree);
        assert_eq!(checkout.repository_key, "/src/acme/.git");
        assert_eq!(checkout.checkout_key, "/wt/fix");
        assert_eq!(checkout.repo_name, "acme");
        assert_eq!(checkout.checkout_name, "fix");
    }

    #[test]
    fn a_detached_head_has_no_branch_and_no_counts() {
        let out = "gitdir=/src/acme/.git\ncommon=/src/acme/.git\ntop=/src/acme\nbare=false\nbranch=\nab=\n";
        let facts = parse(out, "core-a", "/src/acme").unwrap();
        assert_eq!(facts.branch, None);
        assert_eq!(facts.ahead_behind, None);
        assert!(facts.checkout.is_some());
    }

    #[test]
    fn a_bare_repository_is_named_without_its_suffix() {
        let out = "gitdir=/srv/acme.git\ncommon=/srv/acme.git\ntop=\nbare=true\nbranch=main\nab=\n";
        let checkout = parse(out, "core-a", "/srv/acme.git")
            .unwrap()
            .checkout
            .unwrap();
        assert!(checkout.is_bare);
        assert_eq!(checkout.repo_name, "acme");
        assert_eq!(checkout.checkout_key, "/srv/acme.git");
    }

    #[test]
    fn output_that_is_not_the_scripts_yields_nothing() {
        assert_eq!(parse("", "core-a", "/x"), None);
        assert_eq!(parse("  PID  PPID ELAPSED COMMAND\n", "core-a", "/x"), None);
        assert_eq!(parse("gitdir=\n", "core-a", "/x"), None);
    }

    #[test]
    fn observed_zero_divergence_is_kept_and_malformed_counts_are_unknown() {
        let zero = MAIN.replace("ab=2\t1", "ab=0\t0");
        assert_eq!(
            parse(&zero, "c", "/x").unwrap().ahead_behind,
            Some(AheadBehind {
                ahead: 0,
                behind: 0
            })
        );
        let odd = MAIN.replace("ab=2\t1", "ab=2 1 9");
        assert_eq!(parse(&odd, "c", "/x").unwrap().ahead_behind, None);
    }

    #[test]
    fn the_probe_directory_follows_the_foreground_and_skips_described_or_finished_records() {
        let mut t = term("t1");
        assert_eq!(
            key_of(&t),
            Some(Key {
                machine: None,
                cwd: "/home/user/proj".into()
            })
        );
        t.foreground = Some(hc_proto::terminal::Foreground {
            pid: 7,
            name: "zsh".into(),
            argv: vec!["zsh".into()],
            cwd: "/src/acme".into(),
        });
        assert_eq!(key_of(&t).unwrap().cwd, "/src/acme");

        let mut remote = term("host-b/t2");
        remote.foreground = None;
        assert_eq!(key_of(&remote).unwrap().machine.as_deref(), Some("host-b"));

        let mut described = term("t3");
        described.repository = parse(MAIN, "core-a", "/src/acme");
        assert_eq!(key_of(&described), None);

        let mut finished = term("t4");
        finished.state = "finished".into();
        assert_eq!(key_of(&finished), None);
    }
}
