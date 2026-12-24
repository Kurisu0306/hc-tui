// Derived from herdr-core crates/herdr-core/src/{client,machines}.rs and
// platform/unix.rs at ec8adcdf (Apache-2.0).
//
//! Owned child-process stdio pipe lifecycle shared by the SSH and Docker exec
//! transport backends: bounded 8 KB stderr diagnostic tail, graceful stdin-EOF
//! close, bounded EOF/close timeouts, and `Drop` zombie reaping.

use super::{Error, ExitKind, ReadHalf, WriteHalf};
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

/// Bytes of stderr kept for diagnostics: a tail, never the whole stream, so
/// a chatty child cannot grow memory or block the pipe.
const STDERR_TAIL: usize = 8 * 1024;

/// How long `close` lets a remote `hc connect` exit on its own before the
/// child is killed.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long `close` lets the stderr drain task end on pipe EOF after the
/// child is dead. A descendant process can outlive the child while holding
/// the stderr write end open — that must not hang the close.
const STDERR_DRAIN: Duration = Duration::from_secs(5);

/// How long an unexpected-EOF close still lets a child that is already
/// dying on its own report its real status — real ssh writes its stderr
/// diagnostic and `exit(255)` within microseconds of closing stdout, and
/// that status must beat the kill — before `start_kill` reaps a hung
/// child that ignored stdin EOF.
const EOF_EXIT_GRACE: Duration = Duration::from_millis(100);

/// The owned pieces of a child-process stdio pipe: the child, its stderr
/// drain task, the bounded tail that task fills, and the exit-error label.
pub(crate) struct PipeChild {
    exit_kind: ExitKind,
    target: String,
    child: Option<Child>,
    stderr_task: Option<JoinHandle<()>>,
    tail: Arc<Mutex<VecDeque<u8>>>,
}

/// What `close` reports when it ends cleanly.
#[derive(Debug, Default)]
pub struct Closed {
    /// The child's exit status, where there is a child.
    pub status: Option<ExitStatus>,
    /// What the child's stderr left in the tail, lossy-decoded.
    pub stderr_tail: String,
}

/// What [`Connection::split`](super::Connection::split) leaves of the backend:
/// the owned child process or nothing (a local socket dies with its halves).
/// Dropping it ends and reaps the child.
pub struct Guard {
    pub(crate) child: Option<PipeChild>,
}

impl Guard {
    /// What the child's stderr collected so far, lossy-decoded.
    pub fn stderr_tail(&self) -> String {
        self.child
            .as_ref()
            .map_or_else(String::new, PipeChild::tail)
    }

    /// Graceful close for a split connection: the
    /// [`Connection::close`](super::Connection::close) equivalent for callers
    /// that took the codec halves. Drop the writer half first — the stdin EOF
    /// is what makes a remote `hc connect` exit on its own — then this waits
    /// for the child (bounded, killing it if needed) and reports its status
    /// and stderr tail.
    pub async fn close(self) -> Result<Closed, Error> {
        match self.child {
            None => Ok(Closed::default()),
            Some(child) => child.finish().await,
        }
    }

    /// Prompt close after an unexpected reader EOF or a failed open: the
    /// peer is already gone or never answered, so unlike [`close`](Self::close)
    /// the child gets only [`EOF_EXIT_GRACE`] to report a natural exit —
    /// enough for a dying peer's exit status and stderr tail — before it is
    /// killed and reaped.
    pub(crate) async fn close_eof(self) -> Result<Closed, Error> {
        match self.child {
            None => Ok(Closed::default()),
            Some(child) => child.finish_with(EOF_EXIT_GRACE).await,
        }
    }
}

impl PipeChild {
    /// Spawns `cmd` with stdin/stdout/stderr piped and `kill_on_drop(true)`,
    /// draining stderr into a bounded 8 KB tail.
    pub(crate) fn spawn(
        mut cmd: Command,
        program: &OsStr,
        exit_kind: ExitKind,
        target: String,
    ) -> Result<(ReadHalf, WriteHalf, Self), Error> {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let display = program.to_string_lossy().into_owned();
        let mut child = cmd.spawn().map_err(|source| Error::Spawn {
            program: display,
            source,
        })?;
        let read = Box::pin(child.stdout.take().expect("stdout piped")) as ReadHalf;
        let write = Box::pin(child.stdin.take().expect("stdin piped")) as WriteHalf;
        let mut stderr = child.stderr.take().expect("stderr piped");
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let stderr_task = {
            let tail = Arc::clone(&tail);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = stderr.read(&mut buf).await {
                    let mut tail = tail.lock().unwrap_or_else(|p| p.into_inner());
                    tail.extend(&buf[..n]);
                    while tail.len() > STDERR_TAIL {
                        tail.pop_front();
                    }
                }
            })
        };
        let pipe = Self {
            exit_kind,
            target,
            child: Some(child),
            stderr_task: Some(stderr_task),
            tail,
        };
        Ok((read, write, pipe))
    }

    fn tail(&self) -> String {
        let tail = self.tail.lock().unwrap_or_else(|p| p.into_inner());
        String::from_utf8_lossy(&tail.iter().copied().collect::<Vec<u8>>()).into_owned()
    }

    /// Orderly end: wait for the child up to [`CLOSE_TIMEOUT`], else kill
    /// it; then let the stderr task end on the pipe's EOF, bounded by
    /// [`STDERR_DRAIN`] — a descendant can outlive the child holding the
    /// write end. The handle stays owned by `self` while it is awaited, so
    /// dropping this future mid-await still lets [`Drop`] abort the task.
    pub(crate) async fn finish(self) -> Result<Closed, Error> {
        self.finish_with(CLOSE_TIMEOUT).await
    }

    /// `finish` with `timeout` as the child's natural-exit budget: on
    /// expiry the child is killed, then reaped; the stderr drain bound is
    /// unchanged. A short `timeout` still reports a child that was already
    /// exiting on its own — its waitpid lands well inside the budget.
    pub(crate) async fn finish_with(mut self, timeout: Duration) -> Result<Closed, Error> {
        let mut child = self.child.take().expect("child present until finish");
        let status = match tokio::time::timeout(timeout, child.wait()).await {
            Ok(status) => status.map_err(Error::Io)?,
            Err(_) => {
                child.start_kill().map_err(Error::Io)?;
                child.wait().await.map_err(Error::Io)?
            }
        };
        if let Some(task) = self.stderr_task.as_mut()
            && tokio::time::timeout(STDERR_DRAIN, &mut *task)
                .await
                .is_err()
        {
            task.abort();
        }
        let stderr_tail = self.tail();
        if status.success() {
            Ok(Closed {
                status: Some(status),
                stderr_tail,
            })
        } else {
            Err(Error::Exit {
                kind: self.exit_kind,
                target: self.target.clone(),
                status,
                stderr_tail,
            })
        }
    }
}

impl Drop for PipeChild {
    /// Any path that abandons the pipe — drop, early return, a cancelled
    /// future — kills the child and stops the stderr task. Inside a runtime
    /// a reaper waits on the pid; outside one `kill_on_drop` still applies
    /// and the process is reaped with this one.
    fn drop(&mut self) {
        if let Some(task) = self.stderr_task.take() {
            task.abort();
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(async move {
                    let _ = child.wait().await;
                });
            }
        }
    }
}
