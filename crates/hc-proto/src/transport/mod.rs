// Derived from herdr-core crates/herdr-core/src/{client,machines}.rs and
// platform/unix.rs at ec8adcdf (Apache-2.0).
//
//! One open connection to a core: a Unix socket locally, or one owned child
//! process (`ssh` or `docker exec`) remotely. Gives the codec
//! [`Reader`]/[`Writer`] its read and write halves; the child's lifetime is
//! owned here. On Unix every SSH stream rides one shared login per target
//! through a private control-socket directory prepared here (10-minute persist;
//! askpass prompts are disabled), and stderr is kept as a bounded diagnostic
//! tail.

mod child;
mod control;

pub use child::{Closed, Guard};

use crate::endpoint::{Docker, Endpoint, Remote};
use child::PipeChild;
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::process::ExitStatus;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::process::Command;

/// The read half a codec [`Reader`](crate::codec::Reader) wraps.
pub type ReadHalf = Pin<Box<dyn AsyncRead + Send>>;
/// The write half a codec [`Writer`](crate::codec::Writer) wraps.
pub type WriteHalf = Pin<Box<dyn AsyncWrite + Send>>;

/// One open connection.
pub struct Connection {
    /// Protocol bytes from the core (child stdout or the socket).
    pub read: ReadHalf,
    /// Protocol bytes to the core (child stdin or the socket).
    pub write: WriteHalf,
    backend: Backend,
}

enum Backend {
    Local,
    Child(Box<PipeChild>, &'static str),
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let backend = match self.backend {
            Backend::Local => "local",
            Backend::Child(_, label) => label,
        };
        f.debug_struct("Connection")
            .field("backend", &backend)
            .finish_non_exhaustive()
    }
}

/// Which pipe-child transport exited; owns the wording of the exit message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitKind {
    /// An `ssh` child.
    Ssh,
    /// A `docker exec` child.
    DockerExec,
}

impl std::fmt::Display for ExitKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ExitKind::Ssh => "ssh to",
            ExitKind::DockerExec => "docker exec on",
        })
    }
}

/// A transport failure. Strings carry the endpoint context (path, target,
/// program) — never protocol bytes and never credentials.
#[derive(Debug)]
pub enum Error {
    /// The socket could not be reached, or an existing pipe broke.
    Io(io::Error),
    /// The child executable (`ssh` or `docker`) would not start.
    Spawn { program: String, source: io::Error },
    /// The child process exited nonzero.
    Exit {
        kind: ExitKind,
        target: String,
        status: ExitStatus,
        stderr_tail: String,
    },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Spawn { program, source } => write!(f, "cannot run {program}: {source}"),
            Error::Exit {
                kind,
                target,
                status,
                stderr_tail,
            } => {
                write!(f, "{kind} {target} exited with {status}")?;
                let tail = stderr_tail.trim();
                if !tail.is_empty() {
                    write!(f, ": {tail}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) | Error::Spawn { source: e, .. } => Some(e),
            Error::Exit { .. } => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

/// Opens a connection for a resolved [`Endpoint`]. `program_override` overrides
/// the remote transport executable (`ssh` or `docker`) — tests inject a
/// scripted helper; production passes `None`. Each SSH call opens its own
/// `ssh` child sharing one login per target through [`control::control_dir`];
/// each Docker call spawns `docker exec -i`.
pub async fn connect(
    endpoint: &Endpoint,
    program_override: Option<&OsStr>,
) -> Result<Connection, Error> {
    match endpoint {
        Endpoint::Local(local) => unix(&local.socket).await,
        Endpoint::Remote(remote) => {
            ssh(remote, program_override.unwrap_or(OsStr::new("ssh"))).await
        }
        Endpoint::Docker(docker) => {
            docker_exec(docker, program_override.unwrap_or(OsStr::new("docker"))).await
        }
    }
}

/// Connects a Unix socket at `path` (local endpoint only).
#[cfg(unix)]
async fn unix(path: &Path) -> Result<Connection, Error> {
    let stream = tokio::net::UnixStream::connect(path).await.map_err(|e| {
        Error::Io(io::Error::new(
            e.kind(),
            format!("connect {}: {e}", path.display()),
        ))
    })?;
    let (read, write) = stream.into_split();
    Ok(Connection {
        read: Box::pin(read),
        write: Box::pin(write),
        backend: Backend::Local,
    })
}

/// Runs `ssh <target> 'hc connect …'` as an owned child: stdin/stdout are the
/// protocol pipe, stderr drains into a bounded tail so a flood cannot
/// deadlock the pipe. Batch mode plus askpass disabled means ssh can only
/// fail, never prompt our UI.
async fn ssh(remote: &Remote, program: &OsStr) -> Result<Connection, Error> {
    let control = control::control_dir();
    let mut cmd = Command::new(program);
    cmd.args(remote.argv(control.as_deref()));
    disable_askpass(&mut cmd);
    let (read, write, pipe) = PipeChild::spawn(cmd, program, ExitKind::Ssh, remote.target.clone())?;
    Ok(Connection {
        read,
        write,
        backend: Backend::Child(Box::new(pipe), "ssh"),
    })
}

/// Keeps an askpass helper from prompting in a background reconnect, where a
/// prompt would corrupt the TUI or block the pipe. Covers askpass only.
fn disable_askpass(cmd: &mut Command) {
    cmd.env_remove("SSH_ASKPASS")
        .env("SSH_ASKPASS_REQUIRE", "never");
}

/// Runs `docker [--context=<context>] exec -i [-u <user>] <container> hc connect
/// --session=<session>` as an owned child without a TTY or shell wrapper. A
/// Docker context using `ssh://` makes `docker` run `ssh` itself, so askpass is
/// disabled as for [`ssh`].
async fn docker_exec(docker: &Docker, program: &OsStr) -> Result<Connection, Error> {
    let mut cmd = Command::new(program);
    cmd.args(docker.argv());
    disable_askpass(&mut cmd);
    let (read, write, pipe) =
        PipeChild::spawn(cmd, program, ExitKind::DockerExec, docker.container.clone())?;
    Ok(Connection {
        read,
        write,
        backend: Backend::Child(Box::new(pipe), "docker"),
    })
}

impl Connection {
    /// The codec halves and, for remote transports, the owned child guard.
    /// Splitting hands the caller the I/O while [`Guard`] keeps the child's
    /// lifetime.
    pub fn split(
        self,
    ) -> (
        crate::codec::Reader<ReadHalf>,
        crate::codec::Writer<WriteHalf>,
        Guard,
    ) {
        let Connection {
            read,
            write,
            backend,
        } = self;
        let guard = match backend {
            Backend::Local => Guard { child: None },
            Backend::Child(child, _) => Guard {
                child: Some(*child),
            },
        };
        (
            crate::codec::Reader::new(read),
            crate::codec::Writer::new(write),
            guard,
        )
    }

    /// The same connection with its transport reads and writes counted
    /// into `stats`.
    pub fn counted(self, stats: &Arc<crate::stats::ConnStats>) -> Connection {
        use crate::stats::Counted;
        Connection {
            read: Box::pin(Counted::new(self.read, Arc::clone(stats))),
            write: Box::pin(Counted::new(self.write, Arc::clone(stats))),
            backend: self.backend,
        }
    }

    /// Ends the connection: the write side closes first (remote `hc connect`
    /// exits on stdin EOF), then the child exits or is killed and its stderr
    /// tail is collected.
    pub async fn close(self) -> Result<Closed, Error> {
        let Connection { write, backend, .. } = self;
        drop(write);
        match backend {
            Backend::Local => Ok(Closed::default()),
            Backend::Child(child, _) => child.finish().await,
        }
    }
}
