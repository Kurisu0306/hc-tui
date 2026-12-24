// Derived from herdr-app defaults/mods/worktree/main.js (`modules`,
// `submodules`) (Apache-2.0).
//! Pure submodule-check helpers for the worktree remove safety checks:
//! the argv shapes and the `-z` config record parsing. The recursive
//! walk over `machine.exec` lives in `operations::worktree_submodules`.

/// The checkout's absolute git dir (`rev-parse --absolute-git-dir`).
pub(crate) fn absolute_git_dir_argv(top: &str) -> Vec<String> {
    ["git", "-C", top, "rev-parse", "--absolute-git-dir"]
        .map(str::to_owned)
        .to_vec()
}

/// The submodule paths recorded in a `.gitmodules` source: `--file` for
/// the checkout's own, `--blob HEAD:.gitmodules` for a nested one.
pub(crate) fn submodule_config_argv(git_dir: &str, source: &[&str]) -> Vec<String> {
    let mut argv = vec!["git".to_owned(), "--git-dir".to_owned(), git_dir.to_owned()];
    argv.extend(["config"].map(str::to_owned));
    argv.extend(source.iter().map(|s| (*s).to_owned()));
    argv.extend(["-z", "--get-regexp", r"^submodule\..*\.path$"].map(str::to_owned));
    argv
}

/// One `submodule.<name>.path` record: the name and its path. `-z`
/// records are `key\nvalue` ended by NUL, so names and paths may hold
/// spaces.
pub(crate) fn parse_submodule_paths(out: &str) -> Vec<(String, String)> {
    out.split('\0')
        .filter(|record| !record.is_empty())
        .filter_map(|record| {
            let at = record.find('\n')?;
            let key = &record[..at];
            let name = key.strip_prefix("submodule.")?.strip_suffix(".path")?;
            Some((name.to_owned(), record[at + 1..].to_owned()))
        })
        .collect()
}

/// Whether a submodule's git dir exists (never checked out → skip).
pub(crate) fn submodule_exists_argv(module_dir: &str) -> Vec<String> {
    ["git", "--git-dir", module_dir, "rev-parse", "--git-dir"]
        .map(str::to_owned)
        .to_vec()
}

/// Whether a submodule's `HEAD` tree carries a `.gitmodules` (nested
/// submodules). A positive tree query: a broken repo exits non-zero
/// instead of reading as "no nested modules".
pub(crate) fn submodule_has_modules_argv(module_dir: &str) -> Vec<String> {
    [
        "git",
        "--git-dir",
        module_dir,
        "ls-tree",
        "--name-only",
        "HEAD",
        "--",
        ".gitmodules",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Commits that exist nowhere else: reachable from some ref (or `HEAD`)
/// but from no remote. The commit the parent pins gets no exemption: the
/// parent records only its hash, so a pinned commit that was never
/// pushed is lost with the checkout.
pub(crate) fn submodule_unpushed_argv(module_dir: &str) -> Vec<String> {
    ["git", "--git-dir", module_dir]
        .into_iter()
        .chain(["rev-list", "-n1", "--all", "--not", "--remotes"])
        .map(str::to_owned)
        .collect()
}

/// A submodule's own dirty state, read in its work tree with the same
/// overrides as the checkout's status: the submodule's config (its own
/// `status.showUntrackedFiles=no`, say) must not hide files the forced
/// removal deletes. `--git-dir` plus `--work-tree` pins the repo, so a
/// folder that is not a checkout never falls through to the parent's.
pub(crate) fn submodule_status_argv(module_dir: &str, work_tree: &str) -> Vec<String> {
    ["git", "--git-dir", module_dir, "--work-tree", work_tree]
        .into_iter()
        .chain([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--ignore-submodules=none",
        ])
        .map(str::to_owned)
        .collect()
}

/// A submodule name that stays inside `<git dir>/modules/`: non-empty,
/// no `..` component, no leading separator, no NUL or line break. Names
/// come from repository content, so they are checked before they build
/// a path.
pub(crate) fn valid_submodule_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['/', '\\'])
        && !name.contains(['\0', '\n', '\r', '\\'])
        && !name.split('/').any(|part| part == ".." || part.is_empty())
}

/// A submodule path that stays inside its checkout: relative, no `..`.
pub(crate) fn valid_submodule_path(path: &str) -> bool {
    valid_submodule_name(path) && !path.contains(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nul_records_with_spaces_in_names_and_paths() {
        let out = "submodule.lib core.path\nvendor/lib core\0submodule.sub.path\nsub\0";
        assert_eq!(
            parse_submodule_paths(out),
            vec![
                ("lib core".to_owned(), "vendor/lib core".to_owned()),
                ("sub".to_owned(), "sub".to_owned()),
            ]
        );
        assert!(parse_submodule_paths("").is_empty());
        assert!(parse_submodule_paths("not-a-record\0").is_empty());
    }

    #[test]
    fn unpushed_rev_list_excludes_remotes_only() {
        assert_eq!(
            submodule_unpushed_argv("/repo/.git/modules/sub"),
            [
                "git",
                "--git-dir",
                "/repo/.git/modules/sub",
                "rev-list",
                "-n1",
                "--all",
                "--not",
                "--remotes"
            ]
        );
    }

    #[test]
    fn names_and_paths_stay_inside_their_parent() {
        for ok in ["sub", "vendor/lib core", "a/b"] {
            assert!(valid_submodule_name(ok), "{ok}");
            assert!(valid_submodule_path(ok), "{ok}");
        }
        for bad in [
            "", "..", "../x", "a/../b", "/abs", "a//b", "a\\b", "a\nb", "a/",
        ] {
            assert!(!valid_submodule_name(bad), "{bad:?}");
        }
        assert!(!valid_submodule_path("C:/x"));
    }

    #[test]
    fn config_argv_reads_file_or_blob_sources() {
        assert_eq!(
            submodule_config_argv("/repo/.git", &["--file", "/repo/.gitmodules"]),
            [
                "git",
                "--git-dir",
                "/repo/.git",
                "config",
                "--file",
                "/repo/.gitmodules",
                "-z",
                "--get-regexp",
                r"^submodule\..*\.path$"
            ]
        );
        assert_eq!(
            submodule_config_argv("/repo/.git/modules/sub", &["--blob", "HEAD:.gitmodules"]),
            [
                "git",
                "--git-dir",
                "/repo/.git/modules/sub",
                "config",
                "--blob",
                "HEAD:.gitmodules",
                "-z",
                "--get-regexp",
                r"^submodule\..*\.path$"
            ]
        );
    }
}
