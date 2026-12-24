// Derived from herdr src/worktree.rs (Apache-2.0).
//! Pure git-worktree helpers for the worktree actions (issue #129).
//! herdr runs these commands on its own server; hc-tui runs them on the
//! terminal's machine through `machine.exec`, so every command is an argv
//! vector with an explicit `-C` root instead of a local process. The
//! locked-worktree field and the status flags follow herdr-app
//! `defaults/mods/worktree/main.js` (Apache-2.0).

const DEFAULT_WORKTREE_PREFIX: &str = "worktree";

/// The reference's generated branch name: `worktree/<adjective>-<noun>-<hex4>`,
/// stable for a seed (the create overlay seeds it from the clock).
pub fn generated_branch_slug(seed: u64) -> String {
    let adjectives = [
        "brave", "calm", "clear", "green", "lucky", "quiet", "rapid", "silver",
    ];
    let nouns = [
        "river", "cloud", "field", "forest", "harbor", "meadow", "stone", "valley",
    ];
    let adjective = adjectives[(seed as usize) % adjectives.len()];
    let noun = nouns[((seed / adjectives.len() as u64) as usize) % nouns.len()];
    let suffix = seed & 0xffff;
    format!("{DEFAULT_WORKTREE_PREFIX}/{adjective}-{noun}-{suffix:04x}")
}

/// A branch name as one safe folder component: ASCII alphanumerics kept
/// (lowercased), every other run collapsed to one `-`, edges trimmed.
/// Symbol-only names fall back to the prefix so they never share a folder
/// with an empty slug.
pub fn branch_to_path_slug(branch: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = false;
    for ch in branch.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_was_dash = false;
        } else if !last_was_dash {
            slug.push('-');
            last_was_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        DEFAULT_WORKTREE_PREFIX.to_string()
    } else {
        trimmed
    }
}

/// `~` and `~/…` against the machine's home (herdr-app `root`); other
/// paths pass through. Backslashes normalize to `/` first, so a Windows
/// home still joins a `~/` setting.
pub fn expand_tilde(path: &str, home: &str) -> String {
    let path = path.replace('\\', "/");
    let home = home.replace('\\', "/").trim_end_matches('/').to_owned();
    if path == "~" {
        return home;
    }
    match path.strip_prefix("~/") {
        Some(rest) => format!("{home}/{rest}"),
        None => path,
    }
}

/// The checkout path preview `<root>/<repo>/<branch-slug>`. The separator
/// follows the root's own style — this is a path on the terminal's
/// machine, not on the machine drawing the dialog (herdr TUI
/// `checkout_path_preview`).
pub fn checkout_path(root: &str, repo: &str, branch: &str) -> String {
    let separator = if !root.starts_with('/') && root.contains('\\') {
        '\\'
    } else {
        '/'
    };
    format!(
        "{}{separator}{repo}{separator}{}",
        root.trim_end_matches(separator),
        branch_to_path_slug(branch)
    )
}

/// One `git worktree list --porcelain` record. `locked` is `Some("")` for
/// a bare `locked` line, `Some(reason)` for `locked <reason>` (herdr-app).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeEntry {
    pub path: String,
    pub branch: Option<String>,
    pub is_bare: bool,
    pub is_detached: bool,
    pub is_prunable: bool,
    pub locked: Option<String>,
}

/// Parses the porcelain list: blank-line separated blocks, `worktree`
/// starts a record, `branch refs/heads/…` names it, `bare`/`detached`/
/// `prunable`/`locked` flag it. A trailing block without a blank line
/// still finishes.
pub fn parse_worktree_list(output: &str) -> Vec<WorktreeEntry> {
    let mut entries = Vec::new();
    let mut current: Option<WorktreeEntry> = None;
    for line in output.lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            continue;
        }
        if let Some(path) = line.strip_prefix("worktree ") {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            current = Some(WorktreeEntry {
                path: path.to_owned(),
                branch: None,
                is_bare: false,
                is_detached: false,
                is_prunable: false,
                locked: None,
            });
            continue;
        }
        let Some(entry) = current.as_mut() else {
            continue;
        };
        if let Some(branch) = line.strip_prefix("branch ") {
            entry.branch = Some(
                branch
                    .strip_prefix("refs/heads/")
                    .unwrap_or(branch)
                    .to_owned(),
            );
        } else if line == "detached" {
            entry.is_detached = true;
        } else if line == "bare" {
            entry.is_bare = true;
        } else if line.starts_with("prunable") {
            entry.is_prunable = true;
        } else if line == "locked" {
            entry.locked = Some(String::new());
        } else if let Some(reason) = line.strip_prefix("locked ") {
            entry.locked = Some(reason.to_owned());
        }
    }
    entries
}

/// The repository a folder belongs to (herdr-app `repoOf`): its checkout
/// top, the main checkout path, the display name and whether the folder
/// is a linked worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoFacts {
    pub top: String,
    pub main: String,
    pub name: String,
    pub linked: bool,
}

/// Derives the facts from `rev-parse --show-toplevel`,
/// `--path-format=absolute --git-dir` and `--git-common-dir` stdout. A bare
/// repo hidden beside its worktrees (`<project>/.bare`) is named after its
/// project.
pub fn repo_facts(top: &str, git_dir: &str, common: &str) -> RepoFacts {
    // Only git's line ending goes: a trailing space is part of a folder
    // name, and `feat ` must not collide with `feat`.
    let strip = |path: &str| {
        path.trim_end_matches(['\r', '\n'])
            .trim_end_matches('/')
            .to_owned()
    };
    let (top, git_dir, common) = (strip(top), strip(git_dir), strip(common));
    // A main checkout's git dir is the common dir; a linked worktree's is
    // `<common>/worktrees/<name>`. Comparing the top folder against
    // `<common>/.git` reads submodule and `--separate-git-dir` checkouts as
    // linked.
    let linked = git_dir != common;
    let main = if linked {
        common.strip_suffix("/.git").unwrap_or(&common).to_owned()
    } else {
        top.clone()
    };
    let base = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    let name = if base(&main) == ".bare" {
        main.strip_suffix("/.bare")
            .map(base)
            .unwrap_or_else(|| base(&main))
    } else {
        base(&main)
    };
    RepoFacts {
        linked,
        top,
        main,
        name,
    }
}

/// `git -C <root>` prefix every command shares.
fn git(root: &str) -> Vec<String> {
    ["git", "-C", root].map(str::to_owned).to_vec()
}

/// The two read-only facts the actions start from (herdr-app `repoOf`).
pub fn rev_parse_argv(cwd: &str) -> Vec<String> {
    let mut argv = git(cwd);
    argv.extend(
        [
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-dir",
            "--git-common-dir",
        ]
        .map(str::to_owned),
    );
    argv
}

/// The porcelain list; `core.quotePath=false` keeps non-ASCII paths raw
/// (herdr-app `remove`).
pub fn worktree_list_argv(root: &str) -> Vec<String> {
    let mut argv = git(root);
    argv.extend(
        [
            "-c",
            "core.quotePath=false",
            "worktree",
            "list",
            "--porcelain",
        ]
        .map(str::to_owned),
    );
    argv
}

/// Whether a local branch exists: exit 0 yes, exit 1 no (herdr
/// `local_branch_exists`).
pub fn show_ref_argv(root: &str, branch: &str) -> Vec<String> {
    let mut argv = git(root);
    argv.extend(["show-ref", "--verify", "--quiet"].map(str::to_owned));
    argv.push(format!("refs/heads/{branch}"));
    argv
}

/// A new branch from `base` (usually `HEAD`), checked out at `path`.
pub fn add_new_branch_argv(root: &str, path: &str, branch: &str, base: &str) -> Vec<String> {
    let mut argv = git(root);
    argv.extend(["worktree", "add", "-b", branch, "--", path, base].map(str::to_owned));
    argv
}

/// An existing branch checked out at `path`.
pub fn add_existing_branch_argv(root: &str, path: &str, branch: &str) -> Vec<String> {
    let mut argv = git(root);
    argv.extend(["worktree", "add", "--", path, branch].map(str::to_owned));
    argv
}

/// Removes the checkout at `path`; the branch stays (herdr
/// `build_worktree_remove_command`).
pub fn remove_argv(root: &str, path: &str, force: bool) -> Vec<String> {
    let mut argv = git(root);
    argv.extend(["worktree", "remove"].map(str::to_owned));
    if force {
        argv.push("--force".into());
    }
    argv.push(path.to_owned());
    argv
}

/// Dirty check that takes no optional locks and skips the fsmonitor
/// (herdr-app `remove`/`init`). The flags override the repo's own
/// config: `status.showUntrackedFiles=no` would hide untracked files
/// that `git worktree remove --force` deletes, and a submodule setting
/// of `ignore=all` would hide a dirty submodule.
pub fn status_argv(top: &str) -> Vec<String> {
    let mut argv = git(top);
    argv.extend(
        [
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--ignore-submodules=none",
        ]
        .map(str::to_owned),
    );
    argv
}

/// Git's refusal that a forced remove may override: modified/untracked
/// files, or submodules whose history goes with the checkout (herdr
/// `is_dirty_worktree_remove_error`, English diagnostics).
pub fn is_dirty_remove_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    (lower.contains("contains modified or untracked files")
        && lower.contains("use --force to delete it"))
        || lower.contains("working trees containing submodules cannot be moved or removed")
}

/// Git no longer knows the checkout (herdr
/// `is_not_working_tree_remove_error`).
pub fn is_not_working_tree_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("is not a working tree") || lower.contains("is not a worktree")
}

/// A branch name the add command can take: not empty, no leading `-`
/// (git would read it as an option), no whitespace or control
/// characters. Git's own ref rules still apply on top.
pub fn validate_branch(branch: &str) -> Result<(), String> {
    if branch.is_empty() {
        return Err("branch is required".into());
    }
    if branch.starts_with('-') {
        return Err("branch names cannot start with '-'".into());
    }
    if branch.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("branch names cannot contain spaces or control characters".into());
    }
    Ok(())
}

/// The registered checkout at `path`: an exact match that git still
/// tracks (neither bare nor prunable). The remove flow refuses any
/// other outcome before it closes a terminal.
pub fn registered_checkout(output: &str, path: &str) -> Result<WorktreeEntry, String> {
    let entry = parse_worktree_list(output)
        .into_iter()
        .find(|entry| entry.path == path)
        .ok_or_else(|| "Git does not list this checkout as a worktree.".to_owned())?;
    if entry.is_bare || entry.is_prunable {
        return Err("Git no longer tracks this checkout; run `git worktree prune`.".into());
    }
    Ok(entry)
}

/// The locked refusal line for a porcelain `locked` record (empty when
/// git gave no reason), shared by the remove worker and the overlay.
pub fn locked_message(reason: &str) -> String {
    if reason.is_empty() {
        "This worktree is locked.".to_owned()
    } else {
        format!("This worktree is locked: {reason}")
    }
}

#[cfg(test)]
#[path = "worktree_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "worktree_git_tests.rs"]
mod git_tests;

#[cfg(test)]
#[path = "worktree_submodule_git_tests.rs"]
mod submodule_git_tests;
