// Derived from herdr src/worktree.rs tests (Apache-2.0).
use super::*;

#[test]
fn generated_branch_slug_is_worktree_namespaced_and_stable() {
    assert_eq!(generated_branch_slug(0), "worktree/brave-river-0000");
    assert_eq!(generated_branch_slug(9), "worktree/calm-cloud-0009");
}

#[test]
fn branch_to_path_slug_makes_branch_safe_folder_name() {
    assert_eq!(
        branch_to_path_slug("worktree/brave-river"),
        "worktree-brave-river"
    );
    assert_eq!(
        branch_to_path_slug("issue/137 Worktree Spaces"),
        "issue-137-worktree-spaces"
    );
    assert_eq!(branch_to_path_slug("///"), "worktree");
}

#[test]
fn expand_tilde_uses_the_machines_home() {
    assert_eq!(
        expand_tilde("~/.herdr/worktrees", "/home/user"),
        "/home/user/.herdr/worktrees"
    );
    assert_eq!(expand_tilde("~", "/home/user/"), "/home/user");
    assert_eq!(
        expand_tilde("/tmp/worktrees", "/home/user"),
        "/tmp/worktrees"
    );
    assert_eq!(
        expand_tilde("~\\.herdr\\worktrees", "C:\\Users\\alice"),
        "C:/Users/alice/.herdr/worktrees"
    );
}

#[test]
fn checkout_path_style_follows_the_root_not_the_client() {
    assert_eq!(
        checkout_path("/worktrees/", "repo", "feature/a"),
        "/worktrees/repo/feature-a"
    );
    assert_eq!(
        checkout_path(r"C:\worktrees\", "repo", "feature/a"),
        r"C:\worktrees\repo\feature-a"
    );
    assert_eq!(
        checkout_path(r"\\server\share", "repo", "feature/a"),
        r"\\server\share\repo\feature-a"
    );
}

#[test]
fn parses_git_worktree_list_porcelain() {
    let output = "\
worktree /repo/main
HEAD abc
branch refs/heads/main

worktree /repo/issue
HEAD def
branch refs/heads/worktree/issue

worktree /repo/detached
HEAD fed
detached
prunable stale

worktree /repo/locked
HEAD aaa
branch refs/heads/locked-branch
locked reason here

worktree /repo/bare-locked
HEAD bbb
bare
locked
";
    let entries = parse_worktree_list(output);
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[0].path, "/repo/main");
    assert_eq!(entries[0].branch.as_deref(), Some("main"));
    assert_eq!(entries[1].branch.as_deref(), Some("worktree/issue"));
    assert!(entries[2].is_detached && entries[2].is_prunable);
    assert_eq!(entries[2].branch, None);
    assert_eq!(entries[3].locked.as_deref(), Some("reason here"));
    assert_eq!(entries[4].locked.as_deref(), Some(""));
    assert!(entries[4].is_bare);
}

#[test]
fn repo_facts_name_main_and_linked_checkouts() {
    let main = repo_facts(
        "/home/user/acme-shop",
        "/home/user/acme-shop/.git",
        "/home/user/acme-shop/.git",
    );
    assert_eq!(main.name, "acme-shop");
    assert_eq!(main.main, "/home/user/acme-shop");
    assert!(!main.linked);
    let linked = repo_facts(
        "/home/user/.herdr/worktrees/acme-shop/feat-x",
        "/home/user/acme-shop/.git/worktrees/feat-x",
        "/home/user/acme-shop/.git",
    );
    assert!(linked.linked);
    assert_eq!(linked.name, "acme-shop");
    assert_eq!(linked.main, "/home/user/acme-shop");
    let bare = repo_facts(
        "/home/user/acme-shop/.bare",
        "/home/user/acme-shop/.bare",
        "/home/user/acme-shop/.bare",
    );
    assert_eq!(bare.name, "acme-shop");
}

#[test]
fn repo_facts_keep_a_submodule_and_separate_git_dir_checkout_as_main() {
    let submodule = repo_facts(
        "/home/user/parent/backend/ultron-statistics",
        "/home/user/parent/.git/modules/backend/modules/ultron-statistics",
        "/home/user/parent/.git/modules/backend/modules/ultron-statistics",
    );
    assert!(!submodule.linked);
    assert_eq!(
        submodule.main,
        "/home/user/parent/backend/ultron-statistics"
    );
    assert_eq!(submodule.name, "ultron-statistics");
    let separate = repo_facts(
        "/home/user/repo",
        "/home/user/sep-git",
        "/home/user/sep-git",
    );
    assert!(!separate.linked);
    assert_eq!(separate.main, "/home/user/repo");
    assert_eq!(separate.name, "repo");
}

#[test]
fn add_commands_check_out_new_and_existing_branches() {
    assert_eq!(
        add_new_branch_argv("/repo/herdr", "/w/herdr/feat", "feat", "HEAD"),
        [
            "git",
            "-C",
            "/repo/herdr",
            "worktree",
            "add",
            "-b",
            "feat",
            "--",
            "/w/herdr/feat",
            "HEAD"
        ]
    );
    assert_eq!(
        add_existing_branch_argv("/repo/herdr", "/w/herdr/feat", "feat"),
        [
            "git",
            "-C",
            "/repo/herdr",
            "worktree",
            "add",
            "--",
            "/w/herdr/feat",
            "feat"
        ]
    );
    assert_eq!(
        show_ref_argv("/repo/herdr", "feat"),
        [
            "git",
            "-C",
            "/repo/herdr",
            "show-ref",
            "--verify",
            "--quiet",
            "refs/heads/feat"
        ]
    );
}

#[test]
fn remove_command_preserves_the_branch_and_forces_only_when_asked() {
    assert_eq!(
        remove_argv("/repo/herdr", "/w/herdr/issue-137", false),
        [
            "git",
            "-C",
            "/repo/herdr",
            "worktree",
            "remove",
            "/w/herdr/issue-137"
        ]
    );
    assert_eq!(
        remove_argv("/repo/herdr", "/w/herdr/issue-137", true),
        [
            "git",
            "-C",
            "/repo/herdr",
            "worktree",
            "remove",
            "--force",
            "/w/herdr/issue-137"
        ]
    );
}

#[test]
fn dirty_remove_error_detection_matches_git_force_hint() {
    assert!(is_dirty_remove_error(
        "fatal: '/w/herdr' contains modified or untracked files, use --force to delete it"
    ));
    assert!(is_dirty_remove_error(
        "fatal: working trees containing submodules cannot be moved or removed"
    ));
    assert!(!is_dirty_remove_error(
        "fatal: '/w/herdr' is a missing but already registered worktree"
    ));
    assert!(!is_dirty_remove_error(
        "fatal: '/w/herdr' contains a locked worktree, use --force only if you know why"
    ));
}

#[test]
fn not_working_tree_error_detection_matches_both_phrasings() {
    assert!(is_not_working_tree_error(
        "fatal: '/w' is not a working tree"
    ));
    assert!(is_not_working_tree_error("fatal: '/w' is not a worktree"));
    assert!(!is_not_working_tree_error("fatal: '/w' is locked"));
}

#[test]
fn validate_branch_refuses_names_git_would_read_as_options() {
    assert!(validate_branch("worktree/feat-x").is_ok());
    assert!(validate_branch("").is_err());
    assert!(validate_branch("--detach").is_err());
    assert!(validate_branch("-b").is_err());
    assert!(validate_branch("two words").is_err());
    assert!(validate_branch("tab\there").is_err());
}

#[test]
fn registered_checkout_needs_an_exact_tracked_match() {
    let list = "worktree /w/repo\nHEAD a\nbranch refs/heads/main\n\n\
                worktree /w/repo/feat\nHEAD b\nbranch refs/heads/feat\nlocked why\n\n\
                worktree /w/repo/gone\nHEAD c\ndetached\nprunable gitdir file points nowhere\n\n\
                worktree /w/repo/bare\nbare\n\n";
    assert_eq!(
        registered_checkout(list, "/w/repo/feat").unwrap().locked,
        Some("why".into())
    );
    // A prefix or a lookalike is no match.
    assert!(registered_checkout(list, "/w/repo/fea").is_err());
    assert!(registered_checkout(list, "/w/repo/feat ").is_err());
    assert!(registered_checkout(list, "/w/other").is_err());
    // Git no longer tracks a prunable or bare entry.
    assert!(registered_checkout(list, "/w/repo/gone").is_err());
    assert!(registered_checkout(list, "/w/repo/bare").is_err());
}

#[test]
fn repo_facts_keeps_a_trailing_space_in_a_checkout_name() {
    let spaced = repo_facts(
        "/w/repo/feat \n",
        "/repo/.git/worktrees/feat\n",
        "/repo/.git\n",
    );
    let plain = repo_facts(
        "/w/repo/feat\n",
        "/repo/.git/worktrees/feat\n",
        "/repo/.git\n",
    );
    assert_eq!(spaced.top, "/w/repo/feat ");
    assert_ne!(spaced.top, plain.top, "two checkouts stay two checkouts");
    assert_eq!(spaced.main, "/repo");
}

#[test]
fn status_reads_untracked_files_and_submodules_whatever_the_repo_config_says() {
    let argv = status_argv("/w/repo/feat");
    assert!(argv.iter().any(|a| a == "--untracked-files=normal"));
    assert!(argv.iter().any(|a| a == "--ignore-submodules=none"));
}
