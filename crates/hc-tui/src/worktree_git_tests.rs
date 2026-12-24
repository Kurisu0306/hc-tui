// Derived from herdr src/worktree.rs tests (Apache-2.0).
use super::*;
use std::path::{Path, PathBuf};

// Real-git round trips: the argv builders must drive actual git, not just
// compare strings. Repos live in unique temp folders with neutral data.

pub(super) fn unique_temp_path(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("hc-tui-{name}-{}-{nanos}", std::process::id()))
}

pub(super) fn run_argv(repo: &Path, args: &[String]) {
    let status = std::process::Command::new(&args[0])
        .args(&args[1..])
        .current_dir(repo)
        .status()
        .unwrap();
    assert!(status.success(), "command failed: {}", args.join(" "));
}

pub(super) fn run_git(repo: &Path, args: &[&str]) {
    let mut argv = vec!["git".to_owned()];
    argv.extend(args.iter().map(|s| (*s).to_owned()));
    run_argv(repo, &argv);
}

pub(super) fn create_committed_repo(name: &str) -> PathBuf {
    let repo = unique_temp_path(name);
    std::fs::create_dir_all(&repo).unwrap();
    // macOS temp dirs sit behind /var -> /private/var; git reports the
    // canonical path, so compare against it.
    let repo = std::fs::canonicalize(&repo).unwrap();
    run_git(&repo, &["init", "--quiet"]);
    run_git(&repo, &["config", "user.email", "alice@example.invalid"]);
    run_git(&repo, &["config", "user.name", "Alice"]);
    std::fs::write(repo.join("README.md"), "test\n").unwrap();
    run_git(&repo, &["add", "README.md"]);
    run_git(&repo, &["commit", "--quiet", "-m", "initial"]);
    repo
}

#[test]
fn add_and_remove_argv_drive_real_git_and_keep_the_branch() {
    let repo = create_committed_repo("worktree-run-repo");
    let checkout = unique_temp_path("worktree-run-checkout");
    let branch = "worktree/test-create-remove";
    let add = add_new_branch_argv(
        repo.to_str().unwrap(),
        checkout.to_str().unwrap(),
        branch,
        "HEAD",
    );
    run_argv(&repo, &add);
    assert!(checkout.join("README.md").exists());
    let checkout = std::fs::canonicalize(&checkout).unwrap();

    let listed = std::process::Command::new("git")
        .args(worktree_list_argv(repo.to_str().unwrap()).iter().skip(1))
        .output()
        .unwrap();
    let entries = parse_worktree_list(&String::from_utf8_lossy(&listed.stdout));
    assert!(entries.iter().any(|e| e.path == checkout.to_str().unwrap()));
    assert!(entries.iter().any(|e| e.branch.as_deref() == Some(branch)));

    let remove = remove_argv(repo.to_str().unwrap(), checkout.to_str().unwrap(), false);
    run_argv(&repo, &remove);
    assert!(!checkout.exists());
    // The branch stays: show-ref still finds it.
    let show = std::process::Command::new("git")
        .args(show_ref_argv(repo.to_str().unwrap(), branch).iter().skip(1))
        .status()
        .unwrap();
    assert!(show.success());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn status_argv_sees_dirty_files_and_remove_refuses_them_without_force() {
    let repo = create_committed_repo("worktree-dirty-repo");
    let checkout = unique_temp_path("worktree-dirty-checkout");
    let add = add_new_branch_argv(
        repo.to_str().unwrap(),
        checkout.to_str().unwrap(),
        "worktree/dirty",
        "HEAD",
    );
    run_argv(&repo, &add);
    let clean = std::process::Command::new("git")
        .args(status_argv(checkout.to_str().unwrap()).iter().skip(1))
        .output()
        .unwrap();
    assert!(clean.status.success() && clean.stdout.is_empty());

    std::fs::write(checkout.join("README.md"), "dirty\n").unwrap();
    let dirty = std::process::Command::new("git")
        .args(status_argv(checkout.to_str().unwrap()).iter().skip(1))
        .output()
        .unwrap();
    assert!(!dirty.stdout.is_empty());

    let remove = std::process::Command::new("git")
        .args(
            remove_argv(repo.to_str().unwrap(), checkout.to_str().unwrap(), false)
                .iter()
                .skip(1),
        )
        .output()
        .unwrap();
    assert!(!remove.status.success());
    let message = String::from_utf8_lossy(&remove.stderr);
    assert!(is_dirty_remove_error(&message), "{message}");
    assert!(checkout.exists());

    let forced = remove_argv(repo.to_str().unwrap(), checkout.to_str().unwrap(), true);
    run_argv(&repo, &forced);
    assert!(!checkout.exists());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn rev_parse_argv_feeds_repo_facts_on_a_real_linked_worktree() {
    let repo = create_committed_repo("worktree-facts-repo");
    let checkout = unique_temp_path("worktree-facts-checkout");
    let add = add_new_branch_argv(
        repo.to_str().unwrap(),
        checkout.to_str().unwrap(),
        "worktree/facts",
        "HEAD",
    );
    run_argv(&repo, &add);
    let checkout = std::fs::canonicalize(&checkout).unwrap();
    let out = std::process::Command::new("git")
        .args(rev_parse_argv(checkout.to_str().unwrap()).iter().skip(1))
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let facts = repo_facts(
        lines.next().unwrap(),
        lines.next().unwrap(),
        lines.next().unwrap(),
    );
    assert!(facts.linked);
    assert_eq!(facts.top, checkout.to_str().unwrap());
    assert_eq!(facts.main, repo.to_str().unwrap());
    assert_eq!(facts.name, repo.file_name().unwrap().to_str().unwrap());
    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&checkout);
}

pub(super) fn git_output(dir: &str, args: &[&str]) -> std::process::Output {
    std::process::Command::new("git")
        .args(["-C", dir])
        .args(args)
        .output()
        .unwrap()
}

/// A repo whose own config hides untracked files: plain `git status`
/// calls the checkout clean, and `git worktree remove --force` would
/// delete the file. `status_argv` must override the config.
#[test]
fn status_argv_reports_untracked_files_when_the_repo_hides_them() {
    let repo = create_committed_repo("worktree-hidden-untracked-repo");
    run_git(&repo, &["config", "status.showUntrackedFiles", "no"]);
    let checkout = unique_temp_path("worktree-hidden-untracked-checkout");
    run_argv(
        &repo,
        &add_new_branch_argv(
            repo.to_str().unwrap(),
            checkout.to_str().unwrap(),
            "worktree/hidden",
            "HEAD",
        ),
    );
    let top = checkout.to_str().unwrap();
    std::fs::write(checkout.join("notes.txt"), "keep me\n").unwrap();
    assert!(
        git_output(top, &["status", "--porcelain"])
            .stdout
            .is_empty(),
        "the repo config hides the file from plain status"
    );
    let ours = std::process::Command::new("git")
        .args(status_argv(top).iter().skip(1))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&ours.stdout).contains("notes.txt"),
        "status_argv must see the file the forced removal deletes"
    );
    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&checkout);
}

/// `submodule.<name>.ignore=all` hides a modified submodule from plain
/// status; the removal check must still see it.
#[test]
fn status_argv_reports_a_dirty_submodule_when_the_repo_ignores_submodules() {
    let sub = create_committed_repo("worktree-ignored-sub");
    let repo = create_committed_repo("worktree-ignored-sub-repo");
    run_git(
        &repo,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--quiet",
            sub.to_str().unwrap(),
            "sub",
        ],
    );
    run_git(
        &repo,
        &["config", "-f", ".gitmodules", "submodule.sub.ignore", "all"],
    );
    run_git(&repo, &["add", ".gitmodules"]);
    run_git(&repo, &["commit", "--quiet", "-m", "add submodule"]);
    let checkout = unique_temp_path("worktree-ignored-sub-checkout");
    run_argv(
        &repo,
        &add_new_branch_argv(
            repo.to_str().unwrap(),
            checkout.to_str().unwrap(),
            "worktree/ignored-sub",
            "HEAD",
        ),
    );
    run_git(
        &checkout,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
            "--quiet",
        ],
    );
    let top = checkout.to_str().unwrap();
    std::fs::write(checkout.join("sub/README.md"), "edited\n").unwrap();
    assert!(
        git_output(top, &["status", "--porcelain"])
            .stdout
            .is_empty(),
        "ignore=all hides the edited submodule from plain status"
    );
    let ours = std::process::Command::new("git")
        .args(status_argv(top).iter().skip(1))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&ours.stdout).contains("sub"),
        "status_argv must see the edited submodule"
    );
    for dir in [&sub, &repo, &checkout] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn add_existing_branch_argv_checks_out_the_branch_with_real_git() {
    let repo = create_committed_repo("worktree-existing-repo");
    run_git(&repo, &["branch", "feature"]);
    let checkout = unique_temp_path("worktree-existing-checkout");
    run_argv(
        &repo,
        &add_existing_branch_argv(
            repo.to_str().unwrap(),
            checkout.to_str().unwrap(),
            "feature",
        ),
    );
    assert!(checkout.join("README.md").exists());
    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&checkout);
}
