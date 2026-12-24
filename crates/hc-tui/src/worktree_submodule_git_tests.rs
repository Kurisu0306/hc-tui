use super::git_tests::{create_committed_repo, git_output, run_argv, run_git, unique_temp_path};
use super::*;
use crate::worktree_submodules::{
    submodule_has_modules_argv, submodule_status_argv, submodule_unpushed_argv,
};
use std::path::{Path, PathBuf};

// Real-git checks for the submodule safety argv: each test builds a
// repo with one submodule inside a linked checkout, like the remove
// action sees it.

const FILE_PROTOCOL: [&str; 2] = ["-c", "protocol.file.allow=always"];

fn out(argv: &[String]) -> std::process::Output {
    std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .unwrap()
}

/// A linked checkout of a repo with one initialized submodule `sub`,
/// plus the submodule's git dir and work tree. Returns the folders to
/// clean up first.
fn checkout_with_submodule(name: &str) -> (Vec<PathBuf>, PathBuf, String, String) {
    let sub = create_committed_repo(&format!("{name}-sub"));
    let repo = create_committed_repo(&format!("{name}-repo"));
    let mut add = FILE_PROTOCOL.to_vec();
    add.extend(["submodule", "add", "--quiet", sub.to_str().unwrap(), "sub"]);
    run_git(&repo, &add);
    run_git(&repo, &["commit", "--quiet", "-m", "add submodule"]);
    let checkout = unique_temp_path(&format!("{name}-checkout"));
    run_argv(
        &repo,
        &add_new_branch_argv(
            repo.to_str().unwrap(),
            checkout.to_str().unwrap(),
            "worktree/submodule-case",
            "HEAD",
        ),
    );
    let mut update = FILE_PROTOCOL.to_vec();
    update.extend(["submodule", "update", "--init", "--quiet"]);
    run_git(&checkout, &update);
    let top = checkout.to_str().unwrap();
    let git_dir = String::from_utf8(git_output(top, &["rev-parse", "--absolute-git-dir"]).stdout)
        .unwrap()
        .trim()
        .to_owned();
    let module_dir = format!("{git_dir}/modules/sub");
    let work_tree = format!("{top}/sub");
    (
        vec![sub, repo, checkout.clone()],
        checkout,
        module_dir,
        work_tree,
    )
}

fn cleanup(dirs: &[PathBuf]) {
    for dir in dirs {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A submodule whose own config hides untracked files: the parent's
/// status (even with the overrides) reports nothing, and the forced
/// removal would delete the file. The submodule's own status must see it.
#[test]
fn submodule_status_argv_sees_untracked_files_the_submodules_config_hides() {
    let (dirs, checkout, module_dir, work_tree) = checkout_with_submodule("sub-hidden");
    run_git(
        Path::new(&work_tree),
        &["config", "status.showUntrackedFiles", "no"],
    );
    std::fs::write(Path::new(&work_tree).join("notes.txt"), "mine\n").unwrap();
    let parent = out(&status_argv(checkout.to_str().unwrap()));
    assert!(
        String::from_utf8_lossy(&parent.stdout).trim().is_empty(),
        "the parent status honors the submodule's own hiding config"
    );
    let own = out(&submodule_status_argv(&module_dir, &work_tree));
    assert!(
        String::from_utf8_lossy(&own.stdout).contains("notes.txt"),
        "the submodule status must list the untracked file"
    );
    cleanup(&dirs);
}

/// The parent pins a commit made only in the submodule: it sits on no
/// remote, and nothing in the parent holds its objects.
#[test]
fn submodule_unpushed_argv_flags_a_locally_committed_pinned_revision() {
    let (dirs, checkout, module_dir, work_tree) = checkout_with_submodule("sub-pinned");
    let clean = out(&submodule_unpushed_argv(&module_dir));
    assert!(
        String::from_utf8_lossy(&clean.stdout).trim().is_empty(),
        "a fresh submodule has nothing unpushed"
    );
    let sub = Path::new(&work_tree);
    run_git(sub, &["config", "user.email", "alice@example.invalid"]);
    run_git(sub, &["config", "user.name", "Alice"]);
    std::fs::write(sub.join("local.txt"), "local\n").unwrap();
    run_git(sub, &["add", "local.txt"]);
    run_git(sub, &["commit", "--quiet", "-m", "local only"]);
    run_git(
        &checkout,
        &["config", "user.email", "alice@example.invalid"],
    );
    run_git(&checkout, &["config", "user.name", "Alice"]);
    run_git(&checkout, &["add", "sub"]);
    run_git(
        &checkout,
        &["commit", "--quiet", "-m", "pin the local commit"],
    );
    let found = out(&submodule_unpushed_argv(&module_dir));
    assert!(
        !String::from_utf8_lossy(&found.stdout).trim().is_empty(),
        "a pinned but never pushed commit is unpushed"
    );
    cleanup(&dirs);
}

#[test]
fn submodule_has_modules_argv_prints_the_file_only_when_it_exists() {
    let (dirs, _checkout, module_dir, _work_tree) = checkout_with_submodule("sub-nested");
    let none = out(&submodule_has_modules_argv(&module_dir));
    assert!(none.status.success());
    assert!(none.stdout.is_empty(), "no nested modules, no output");
    let broken = out(&submodule_has_modules_argv(&format!(
        "{module_dir}-missing"
    )));
    assert!(
        !broken.status.success(),
        "a broken repo fails instead of reading as `none`"
    );
    cleanup(&dirs);
}
