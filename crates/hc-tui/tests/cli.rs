//! Integration tests for the compiled `hc-tui` binary.
//!
//! Every run clears the inherited environment, then gets an owned scratch
//! HOME/XDG tree plus an explicit `HC_SOCKET`/`HC_SESSION` endpoint that
//! points inside it — never at a real hc session. `PATH` is rebuilt from a
//! scratch `bin/` (first) and the system dirs, so a test can also place a
//! fake `ssh`/`hc` ahead of real tools.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod support;

use support::TestDir;

/// Temporary HOME/XDG/bin/socket directories for one test run.
struct ScratchEnv {
    root: TestDir,
}

impl ScratchEnv {
    fn new() -> Self {
        let root = TestDir::new_in(&scratch_parent(), "hctui-test");
        for dir in [
            "home", "state", "config", "data", "runtime", "socket", "bin",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        Self { root }
    }

    fn missing_socket(&self) -> PathBuf {
        self.root.join("socket").join("missing.sock")
    }
}

/// Parent of the scratch tree. macOS's per-user `$TMPDIR` is so long
/// that the scratch socket path would exceed `sun_path` and tests
/// would fail at endpoint resolution instead of what they assert.
#[cfg(target_os = "macos")]
fn scratch_parent() -> PathBuf {
    PathBuf::from("/tmp")
}

#[cfg(not(target_os = "macos"))]
fn scratch_parent() -> PathBuf {
    std::env::temp_dir()
}

/// A `Command` for the compiled hc-tui binary with nothing inherited and
/// only owned scratch context: HOME, the XDG dirs, `HC_SOCKET`/`HC_SESSION`
/// aimed inside the scratch tree, and PATH led by the empty scratch `bin/`.
fn command(scratch: &ScratchEnv, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hc-tui"));
    cmd.args(args)
        .env_clear()
        // PATH is literal: scratch bin/ (a --remote test must install a
        // fake ssh there first — OpenSSH can still read passwd-home
        // config despite the scratch HOME) plus the system dirs. Nothing
        // inherited.
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", scratch.root.join("bin").display()),
        )
        .env("HOME", scratch.root.join("home"))
        .env("HC_SOCKET", scratch.missing_socket())
        .env("HC_SESSION", "hctui-test-scratch")
        .env("XDG_STATE_HOME", scratch.root.join("state"))
        .env("XDG_CONFIG_HOME", scratch.root.join("config"))
        .env("XDG_DATA_HOME", scratch.root.join("data"))
        .env("XDG_RUNTIME_DIR", scratch.root.join("runtime"))
        .env("TERM", "xterm-256color")
        .current_dir(&scratch.root);
    cmd
}

/// Runs hc-tui to completion under the isolated scratch environment.
fn run_hc_tui(scratch: &ScratchEnv, args: &[&str]) -> Output {
    command(scratch, args).output().unwrap()
}

/// Asserts an isolated child env leaks nothing real: every endpoint/config
/// variable points inside `scratch`.
fn assert_env_isolated(scratch: &ScratchEnv, cmd: &Command) {
    for var in [
        "HOME",
        "HC_SOCKET",
        "XDG_STATE_HOME",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_RUNTIME_DIR",
    ] {
        let val = cmd
            .get_envs()
            .find(|(k, _)| k == &OsStr::new(var))
            .and_then(|(_, v)| v)
            .map(Path::new);
        assert!(
            val.is_some_and(|p| p.starts_with(&scratch.root)),
            "{var} escaped the scratch root: {val:?}"
        );
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn version_prints_the_package_version_and_the_fork_release() {
    let scratch = ScratchEnv::new();
    let output = run_hc_tui(&scratch, &["--version"]);
    assert!(output.status.success());
    let fork = include_str!("../FORK_VERSION").trim();
    assert!(fork.starts_with("fork-"), "{fork}");
    assert_eq!(
        stdout(&output).trim(),
        format!("hc-tui {} ({fork})", env!("CARGO_PKG_VERSION")),
    );
}

#[test]
fn help_describes_options_and_keys_without_connecting() {
    let scratch = ScratchEnv::new();
    let output = run_hc_tui(&scratch, &["--help"]);
    assert!(output.status.success());
    let stdout = stdout(&output);
    assert!(stdout.contains("--help"));
    assert!(stdout.contains("--version"));
    assert!(stdout.contains("--session"));
    assert!(stdout.contains("--remote"));
    assert!(stdout.contains("Ctrl+B"));
    // Help answers before anything connects — the missing socket must
    // still be missing (no attempt wrote anything there).
    assert!(!scratch.missing_socket().exists());
}

#[test]
fn a_non_tty_run_reports_terminal_setup_and_stops() {
    let scratch = ScratchEnv::new();
    assert!(!scratch.missing_socket().exists());
    assert_env_isolated(&scratch, &command(&scratch, &[]));
    // With no controlling TTY (Command::output is piped), the run must
    // fail fast at terminal setup — bounded, not hung reconnecting.
    let output = run_hc_tui(&scratch, &[]);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("terminal"), "stderr: {stderr}");
    assert!(!scratch.missing_socket().exists());
}

#[test]
fn unknown_argument_is_rejected() {
    let scratch = ScratchEnv::new();
    let output = run_hc_tui(&scratch, &["--bogus"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("--bogus"));
    assert!(stderr.contains("--help"));
}

/// Inside a terminal of the core it would connect to, the client stops
/// before any terminal setup or connection instead of nesting.
#[test]
fn a_run_inside_its_own_core_is_refused_unless_overridden() {
    let scratch = ScratchEnv::new();
    let socket = scratch.missing_socket();
    let mut inside = command(&scratch, &[]);
    inside
        .env("HC_TERMINAL_ID", "t1")
        .env("HC_TERMINAL_SOCKET", &socket);
    let output = inside.output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("already running inside"),
        "stderr: {stderr}"
    );
    assert!(!socket.exists());

    // The override reaches terminal setup (no TTY here), not the refusal.
    let mut forced = command(&scratch, &[]);
    forced
        .env("HC_TERMINAL_ID", "t1")
        .env("HC_TERMINAL_SOCKET", &socket)
        .env("HC_TUI_ALLOW_NESTED", "1");
    let stderr = String::from_utf8(forced.output().unwrap().stderr).unwrap();
    assert!(
        !stderr.contains("already running inside"),
        "stderr: {stderr}"
    );
}
