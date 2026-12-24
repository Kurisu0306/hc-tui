//! Docker exec transport tests using scripted fake-docker helpers.
#![cfg(unix)]

#[path = "common/tmp.rs"]
mod tmp;

use hc_proto::codec::{Reader, Writer};
use hc_proto::endpoint::{self, Endpoint};
use hc_proto::transport::{self, Error, ExitKind, ReadHalf, WriteHalf};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tmp::TestDir;

const DEADLINE: Duration = Duration::from_secs(15);

static FIXTURES: OnceLock<TestDir> = OnceLock::new();

/// Every script exists before any test spawns a child (no ETXTBSY). The
/// directory is claimed atomically and privately; a static is never dropped,
/// so an exit handler cleans it.
fn fixtures() -> PathBuf {
    FIXTURES
        .get_or_init(|| {
            let dir = TestDir::new("hc-tui-fake-docker");
            for (name, body) in SCRIPTS {
                let path = dir.join(name);
                std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            unsafe {
                libc::atexit(remove_fixtures);
            }
            dir
        })
        .path()
        .to_path_buf()
}

extern "C" fn remove_fixtures() {
    if let Some(dir) = FIXTURES.get() {
        dir.cleanup();
    }
}

const SCRIPTS: &[(&str, &str)] = &[
    ("echo", "exec cat\n"),
    (
        "argv",
        "printf '%s\\n' \"$#\"\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done\nexec cat\n",
    ),
    (
        "exit",
        "echo 'Error response from daemon: No such container: dev-box' >&2\nexit 125\n",
    ),
    (
        "flood",
        "i=0; while [ $i -lt 5000 ]; do echo \"docker-flood-$i\" >&2; i=$((i+1)); done\nexec cat\n",
    ),
    (
        "env",
        "printf '%s\\n' \"${SSH_ASKPASS-unset}\" \"${SSH_ASKPASS_REQUIRE-unset}\" \"${DOCKER_HOST-unset}\"\nexec cat\n",
    ),
    ("pid", "echo $$ >&2\nexec cat\n"),
    ("hang", "echo $$ >&2\nexec sleep 60\n"),
];

fn fake(name: &str) -> PathBuf {
    fixtures().join(name)
}

fn docker_endpoint(target: &str, session: &str) -> Endpoint {
    Endpoint::Docker(endpoint::docker(target, session).unwrap())
}

async fn connect_fake(
    script: &str,
    target: &str,
    session: &str,
) -> (Reader<ReadHalf>, Writer<WriteHalf>, transport::Guard) {
    let conn = transport::connect(
        &docker_endpoint(target, session),
        Some(fake(script).as_os_str()),
    )
    .await
    .unwrap();
    conn.split()
}

fn reaped(pid: u32) -> bool {
    let err = unsafe { libc::kill(pid as i32, 0) };
    err == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

async fn child_pid(guard: &transport::Guard) -> u32 {
    timeout(async {
        loop {
            let tail = guard.stderr_tail();
            if let Some(pid) = tail.lines().next().and_then(|l| l.trim().parse().ok()) {
                break pid;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
}

async fn timeout<F: std::future::Future>(f: F) -> F::Output {
    tokio::time::timeout(DEADLINE, f)
        .await
        .expect("deadline exceeded")
}

async fn deadline_wait(cond: impl Fn() -> bool) {
    timeout(async {
        while !cond() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

async fn read_argv(reader: &mut Reader<ReadHalf>) -> Vec<String> {
    timeout(async {
        let count_line = reader.read_line().await.unwrap().unwrap();
        let count: usize = String::from_utf8(count_line).unwrap().parse().unwrap();
        let mut args = Vec::with_capacity(count);
        for _ in 0..count {
            let line = reader.read_line().await.unwrap().unwrap();
            args.push(String::from_utf8(line).unwrap());
        }
        args
    })
    .await
}

#[tokio::test]
async fn docker_exec_argv_has_no_tty_and_no_shell_quoting() {
    let (mut reader, writer, guard) = connect_fake("argv", "docker://dev-box", "default").await;
    let args = read_argv(&mut reader).await;
    assert_eq!(
        args,
        vec![
            "exec",
            "-i",
            "dev-box",
            "hc",
            "connect",
            "--session=default"
        ]
    );
    drop(writer);
    let closed = timeout(guard.close()).await.unwrap();
    assert!(closed.status.unwrap().success());

    let (mut reader, writer, guard) =
        connect_fake("argv", "docker://alice@dev-box", "o'clock").await;
    let args = read_argv(&mut reader).await;
    assert_eq!(
        args,
        vec![
            "exec",
            "-i",
            "-u",
            "alice",
            "dev-box",
            "hc",
            "connect",
            "--session=o'clock",
        ]
    );
    drop(writer);
    let closed = timeout(guard.close()).await.unwrap();
    assert!(closed.status.unwrap().success());

    let (mut reader, writer, guard) = connect_fake("argv", "docker://dev-box", "-work").await;
    let args = read_argv(&mut reader).await;
    assert_eq!(args.last().map(String::as_str), Some("--session=-work"));
    assert!(!args.iter().any(|a| a == "--session"));
    drop(writer);
    let closed = timeout(guard.close()).await.unwrap();
    assert!(closed.status.unwrap().success());
}

#[tokio::test]
async fn docker_echo_pipe_round_trip_and_stdin_eof_close() {
    let (mut reader, mut writer, guard) =
        connect_fake("echo", "docker://alice@dev-box", "work").await;
    timeout(async {
        writer
            .write_line(b"{\"jsonrpc\":\"2.0\",\"id\":1}")
            .await
            .unwrap();
        let line = reader.read_line().await.unwrap().unwrap();
        assert_eq!(line, b"{\"jsonrpc\":\"2.0\",\"id\":1}");
    })
    .await;
    drop(writer);
    let closed = timeout(guard.close()).await.unwrap();
    assert!(closed.status.unwrap().success());
}

#[tokio::test]
async fn docker_nonzero_exit_reports_container_and_stderr_tail() {
    let conn = transport::connect(
        &docker_endpoint("docker://alice@dev-box", "default"),
        Some(fake("exit").as_os_str()),
    )
    .await
    .unwrap();
    let err = timeout(conn.close()).await.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.starts_with("docker exec on dev-box exited with "),
        "{msg}"
    );
    assert!(msg.contains("No such container: dev-box"), "{msg}");
    let Error::Exit {
        target,
        status,
        stderr_tail,
        ..
    } = err
    else {
        panic!("expected Exit, got {err:?}");
    };
    assert_eq!(target, "dev-box");
    assert_eq!(status.code(), Some(125));
    assert!(stderr_tail.contains("No such container: dev-box"));
}

#[tokio::test]
async fn docker_stderr_flood_keeps_bounded_tail() {
    let (mut reader, mut writer, guard) =
        connect_fake("flood", "docker://dev-box", "default").await;
    timeout(async {
        writer.write_line(b"{\"id\":2}").await.unwrap();
        assert_eq!(reader.read_line().await.unwrap().unwrap(), b"{\"id\":2}");
    })
    .await;
    deadline_wait(|| guard.stderr_tail().len() >= 8 * 1024).await;
    let tail = guard.stderr_tail();
    assert!(tail.len() <= 8 * 1024, "tail len={}", tail.len());
    assert!(tail.contains("docker-flood-"), "{tail}");
    drop((reader, writer, guard));
}

#[tokio::test]
async fn dropping_unclosed_docker_guard_kills_and_reaps_without_waiting() {
    let (_reader, _writer, guard) = connect_fake("hang", "docker://dev-box", "default").await;
    let pid = child_pid(&guard).await;
    let start = std::time::Instant::now();
    drop(guard);
    deadline_wait(move || reaped(pid)).await;
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "drop took {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn cancelled_docker_close_kills_and_reaps_child() {
    let (_reader, writer, guard) = connect_fake("hang", "docker://dev-box", "default").await;
    let pid = child_pid(&guard).await;
    drop(writer);
    let mut close = Box::pin(guard.close());
    let early = tokio::time::timeout(Duration::from_millis(50), &mut close).await;
    assert!(early.is_err(), "hang child ignores stdin EOF until timeout");
    drop(close);
    deadline_wait(move || reaped(pid)).await;
}

#[tokio::test]
async fn missing_docker_binary_is_a_spawn_error() {
    fixtures();
    let scratch = TestDir::new("hct-docker-missing");
    let missing = scratch.join("docker");
    let err = transport::connect(
        &docker_endpoint("docker://dev-box", "default"),
        Some(missing.as_os_str()),
    )
    .await
    .unwrap_err();
    let Error::Spawn { program, .. } = err else {
        panic!("expected Spawn, got {err:?}");
    };
    assert!(program.contains("docker"), "{program}");
}

const ASKPASS_GATE: &str = "HC_TEST_DOCKER_ASKPASS_INNER";

/// Runs the inner test below in a re-executed test binary whose environment
/// carries an askpass helper, so this multithreaded process never mutates
/// its own environment.
#[test]
fn docker_child_never_inherits_askpass() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "docker_askpass_inner",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("SSH_ASKPASS", "/bin/true")
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("DOCKER_HOST", "sentinel")
        .env(ASKPASS_GATE, "1")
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

#[tokio::test]
async fn docker_askpass_inner() {
    if std::env::var_os(ASKPASS_GATE).is_none() {
        return;
    }
    let (mut reader, writer, guard) = connect_fake("env", "docker://dev-box", "default").await;
    let mut seen = Vec::new();
    for _ in 0..3 {
        let line = timeout(reader.read_line()).await.unwrap().unwrap();
        seen.push(String::from_utf8(line).unwrap());
    }
    // Askpass is disabled; every other variable is inherited unchanged.
    assert_eq!(seen, ["unset", "never", "sentinel"]);
    drop(writer);
    timeout(guard.close()).await.unwrap();
}

/// Rendered `Error::Exit` text is a stable contract (see docs/troubleshooting.md).
#[test]
fn docker_exit_message_renders_trimmed_stderr_tail() {
    use std::os::unix::process::ExitStatusExt;
    let status = std::process::ExitStatus::from_raw(3 << 8);
    let err = Error::Exit {
        kind: ExitKind::DockerExec,
        target: "dev-box".into(),
        status,
        stderr_tail: "\n  boom: refused \n".into(),
    };
    assert_eq!(
        err.to_string(),
        format!("docker exec on dev-box exited with {status}: boom: refused")
    );
}

#[test]
fn docker_exit_message_omits_suffix_for_blank_stderr() {
    use std::os::unix::process::ExitStatusExt;
    let status = std::process::ExitStatus::from_raw(3 << 8);
    for tail in ["", " \n\t "] {
        let err = Error::Exit {
            kind: ExitKind::DockerExec,
            target: "dev-box".into(),
            status,
            stderr_tail: tail.into(),
        };
        assert_eq!(
            err.to_string(),
            format!("docker exec on dev-box exited with {status}")
        );
    }
}
