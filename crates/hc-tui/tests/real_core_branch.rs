//! Opt-in real-core PTY check of the workspace branch: the actual
//! `hc-tui` binary against the core at `HC_TUI_TEST_CORE`, in an isolated
//! scratch session. A terminal started in a scratch Git repo shows its
//! branch under its workspace; a plain folder's workspace shows none. On
//! the fork the branch comes from `repository_facts`, on official `hc`
//! from hc-tui's own `git rev-parse` through `machine.exec`.
//!
//! Ignored by default. Run explicitly with
//!
//! ```sh
//! HC_TUI_TEST_CORE=$(command -v hc) \
//!     cargo test -p hc-tui --test real_core_branch -- --ignored --test-threads=1
//! ```

#![cfg(unix)]

#[path = "common/pty_tui.rs"]
mod pty;
#[path = "../../hc-proto/tests/common/scratch.rs"]
mod scratch;

use std::path::Path;
use std::process::{Command, Stdio};

use hc_proto::client::Client;
use hc_proto::endpoint::Endpoint;
use hc_proto::terminal::RunParams;
use hc_vt::Vt;
use pty::{screen, until};
use scratch::ScratchCore;

/// `git` under a scratch config only: the user's own config never
/// applies, and the commit identity is neutral.
fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=alice",
            "-c",
            "user.email=alice@example.invalid",
        ])
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("run git");
    assert!(status.success(), "git {args:?} failed");
}

/// The screen row right below the first row naming `label`.
fn row_below(vt: &Vt, label: &str) -> Option<String> {
    let text = screen(vt);
    let rows: Vec<&str> = text.lines().collect();
    let at = rows.iter().position(|row| row.contains(label))?;
    rows.get(at + 1).map(|row| (*row).to_owned())
}

#[tokio::test]
#[ignore = "needs HC_TUI_TEST_CORE: a real pinned herdr-core binary"]
async fn real_core_workspace_branch() {
    let scratch = ScratchCore::spawn().await;
    let repo = scratch.work.join("acme-shop");
    let plain = scratch.work.join("notes");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&plain).unwrap();
    git(&repo, &["init", "-q", "-b", "feature-a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    let client = Client::connect(&scratch.endpoint, None::<&std::ffi::OsStr>)
        .await
        .expect("connect to scratch core");
    for (name, cwd) in [("branch-repo", &repo), ("branch-plain", &plain)] {
        client
            .terminal_run(RunParams {
                argv: vec!["sh".into()],
                name: Some(name.into()),
                cwd: Some(cwd.to_string_lossy().into_owned()),
                ..RunParams::default()
            })
            .await
            .unwrap_or_else(|e| panic!("terminal.run {name}: {e}"));
    }
    let Endpoint::Local(local) = &scratch.endpoint else {
        panic!("scratch endpoint is always local");
    };
    let env = pty::env_base(&scratch.root, &scratch.session, &local.socket);
    let mut tui = pty::spawn_tui(&env, &[], &scratch.work);

    assert!(
        until(
            &mut tui,
            |v, _| row_below(v, "acme-shop").is_some_and(|row| row.contains("feature-a"))
                && screen(v).contains("notes"),
            "both workspaces, the repo's with its branch",
        )
        .await,
        "the repo's branch never showed under its workspace:\n{}",
        screen(&tui.vt)
    );
    let shown = screen(&tui.vt);
    let below = row_below(&tui.vt, "notes").unwrap_or_default();
    assert!(
        !below.contains("feature-a"),
        "a branch under the plain folder:\n{shown}"
    );
    assert_eq!(
        shown.matches("feature-a").count(),
        1,
        "one branch:\n{shown}"
    );

    // Detach is covered by real_core_smoke; dropping kills the client.
    drop(tui);
    drop(client);
    scratch.finish().expect("scratch teardown");
}
