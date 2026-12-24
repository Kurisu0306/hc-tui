// Derived from herdr-app defaults/mods/worktree/main.js (`modules`,
// `submodules`) (Apache-2.0).
//! The remove action's submodule walk over `machine.exec`: every
//! submodule repo git keeps for a checkout (nested ones too), and the
//! names of those with commits that exist nowhere else.

use super::worktree::{Git, Ran};
use crate::worktree_submodules as pure;

/// One submodule repo git keeps for the checkout.
struct Module {
    name: String,
    /// Its git dir under the parent's `modules/`.
    dir: String,
    /// Where it is checked out.
    work_tree: String,
}

/// What the submodule walk found at risk.
pub(super) struct SubmoduleReport {
    /// How many submodule repos the checkout has.
    pub count: usize,
    /// Names with commits on no remote.
    pub unpushed: Vec<String>,
    /// Names with uncommitted or untracked files of their own.
    pub dirty: Vec<String>,
}

/// The worktree's submodules, those with unpushed commits and those with
/// files of their own to lose. A failed check propagates — the remove
/// must not proceed without knowing what is at risk (herdr-app
/// `submodules`).
pub(super) async fn check_submodules(git: &Git<'_>, top: &str) -> Result<SubmoduleReport, String> {
    let git_dir = git
        .run(&pure::absolute_git_dir_argv(top), super::worktree::READ)
        .await?;
    if !git_dir.ok() {
        return Err(git_dir.error("git rev-parse failed"));
    }
    let git_dir = git_dir.stdout.trim_end_matches(['\r', '\n']).to_owned();
    let mods = modules(
        git,
        &git_dir,
        &["--file", &format!("{top}/.gitmodules")],
        top,
        "",
    )
    .await?;
    let mut report = SubmoduleReport {
        count: mods.len(),
        unpushed: Vec::new(),
        dirty: Vec::new(),
    };
    for m in &mods {
        let local = git
            .run(
                &pure::submodule_unpushed_argv(&m.dir),
                super::worktree::READ,
            )
            .await?;
        if !local.ok() {
            return Err(local.error(&format!("Couldn't check submodule {}.", m.name)));
        }
        if !local.stdout.trim().is_empty() {
            report.unpushed.push(m.name.clone());
        }
        // The parent's status honors a submodule's own config; ask the
        // submodule with the overrides.
        let status = git
            .run(
                &pure::submodule_status_argv(&m.dir, &m.work_tree),
                super::worktree::READ,
            )
            .await?;
        if !status.ok() {
            return Err(status.error(&format!("Couldn't check submodule {}.", m.name)));
        }
        if !status.stdout.trim().is_empty() {
            report.dirty.push(m.name.clone());
        }
    }
    Ok(report)
}

/// Upper bounds on the walk: a checkout with more submodules, or nested
/// deeper, is refused instead of checked partially.
const MAX_MODULES: usize = 256;
const MAX_DEPTH: usize = 8;

/// Whether a failed `git` call says "there is nothing here" (as opposed
/// to a real failure). `codes` are the exit codes that mean "no"; a
/// `stderr` marker narrows exit 128, which git also uses for fatal
/// errors.
fn absent(ran: &Ran, codes: &[i64], marker: Option<&str>) -> Result<bool, String> {
    let code = ran.exit()?;
    if code == 0 {
        return Ok(false);
    }
    let marked = marker.is_none_or(|m| ran.stderr.to_lowercase().contains(m));
    if codes.contains(&code) && marked {
        Ok(true)
    } else {
        Err(ran.error("git failed"))
    }
}

/// One level of the walk: a `.gitmodules` source in `dir`, whose
/// submodules are checked out under `work_tree`.
struct Frame {
    dir: String,
    source: Vec<String>,
    work_tree: String,
    parent: String,
    depth: usize,
}

/// The submodule repos under `git_dir`, read from `source` (a
/// `.gitmodules` file or blob). Names are only unique within their
/// parent: nested ones carry its name (herdr-app `modules`). The walk
/// is an explicit stack — herdr-app recurses depth-first; the level
/// order here only changes the order names appear in a warning. Every
/// unexpected git answer fails the walk: the remove must not proceed on
/// a guess.
async fn modules(
    git: &Git<'_>,
    git_dir: &str,
    source: &[&str],
    top: &str,
    parent: &str,
) -> Result<Vec<Module>, String> {
    let mut out = Vec::new();
    let mut stack = vec![Frame {
        dir: git_dir.to_owned(),
        source: source.iter().map(|s| (*s).to_owned()).collect(),
        work_tree: top.to_owned(),
        parent: parent.to_owned(),
        depth: 0,
    }];
    while let Some(frame) = stack.pop() {
        if frame.depth > MAX_DEPTH {
            return Err("Submodules are nested too deeply to check safely.".into());
        }
        let source: Vec<&str> = frame.source.iter().map(String::as_str).collect();
        let keys = git
            .run(
                &pure::submodule_config_argv(&frame.dir, &source),
                super::worktree::READ,
            )
            .await?;
        // Exit 1: no submodule keys. A missing `.gitmodules` file exits
        // 128 with git's "no such file" text. Anything else is a failure.
        let code = keys.exit()?;
        let no_file = code == 128 && keys.stderr.to_lowercase().contains("no such file");
        if code == 1 || no_file {
            continue;
        }
        if code != 0 {
            return Err(keys.error("git config failed"));
        }
        for (name, path) in pure::parse_submodule_paths(&keys.stdout) {
            if out.len() >= MAX_MODULES {
                return Err("Too many submodules to check safely.".into());
            }
            if !pure::valid_submodule_name(&name) || !pure::valid_submodule_path(&path) {
                return Err(format!("Submodule {name:?} has an unsafe name or path."));
            }
            let module_dir = format!("{}/modules/{name}", frame.dir);
            let exists = git
                .run(
                    &pure::submodule_exists_argv(&module_dir),
                    super::worktree::READ,
                )
                .await?;
            // Never checked out: git has no repo for it.
            if absent(&exists, &[128], Some("not a git repository"))? {
                continue;
            }
            let full_name = format!("{}{name}", frame.parent);
            let work_tree = format!("{}/{path}", frame.work_tree);
            out.push(Module {
                name: full_name.clone(),
                dir: module_dir.clone(),
                work_tree: work_tree.clone(),
            });
            let nested = git
                .run(
                    &pure::submodule_has_modules_argv(&module_dir),
                    super::worktree::READ,
                )
                .await?;
            // `ls-tree` exits 0 either way: the name is printed only
            // when the file exists. Any failure is a broken repo.
            if !nested.ok() {
                return Err(nested.error("git ls-tree failed"));
            }
            if !nested.stdout.trim().is_empty() {
                stack.push(Frame {
                    dir: module_dir,
                    source: ["--blob", "HEAD:.gitmodules"].map(str::to_owned).to_vec(),
                    work_tree,
                    parent: format!("{full_name}/"),
                    depth: frame.depth + 1,
                });
            }
        }
    }
    Ok(out)
}
