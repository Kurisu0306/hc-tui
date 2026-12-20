#![cfg(unix)]

#[path = "common/tmp.rs"]
mod tmp;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use tmp::{TestDir, create_private_dir, create_private_state_dir};

#[test]
fn create_private_dir_hardens_preexisting_0755_dir_and_nested_child() {
    let root = TestDir::new("hctui-tmp-perm");
    let dir = root.join("state");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();

    create_private_dir(&dir).unwrap();
    let child = dir.join("nested");
    fs::create_dir(&child).unwrap();
    fs::set_permissions(&child, fs::Permissions::from_mode(0o755)).unwrap();
    create_private_dir(&child).unwrap();

    for path in [&dir, &child] {
        let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode & 0o077,
            0,
            "{} must have no group/other bits, got {mode:04o}",
            path.display()
        );
        assert_eq!(mode, 0o700);
    }
}

#[test]
fn create_private_state_dir_hardens_all_scratch_state_levels() {
    let root = TestDir::new("hctui-state-perm");
    let state = root.join("state");
    let herdr_core = state.join("herdr-core");
    let session = herdr_core.join("hctui-test-session");
    fs::create_dir_all(&session).unwrap();
    for path in [&state, &herdr_core, &session] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let created = create_private_state_dir(&root, "hctui-test-session").unwrap();
    assert_eq!(created, session);

    for path in [&state, &herdr_core, &session] {
        let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode & 0o077,
            0,
            "{} must have no group/other bits, got {mode:04o}",
            path.display()
        );
        assert_eq!(mode, 0o700);
    }
}

const UMASK_GATE: &str = "HC_TEST_TMP_UMASK_INNER";

/// Re-executes this test binary under `umask 000`: the scratch directory must
/// still be private, because the mode is set at the atomic `mkdir`.
#[test]
fn test_dir_is_private_even_under_umask_000() {
    let exe = std::env::current_exe().unwrap();
    let output = std::process::Command::new("sh")
        .args([
            "-c",
            "umask 000; exec \"$0\" --exact test_dir_umask_inner --nocapture --test-threads=1",
        ])
        .arg(exe)
        .env(UMASK_GATE, "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("1 passed"), "inner test did not run: {text}");
}

#[test]
fn test_dir_umask_inner() {
    if std::env::var_os(UMASK_GATE).is_none() {
        return;
    }
    let dir = TestDir::new("hctui-umask");
    let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "got {mode:04o}");
}
