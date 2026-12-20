//! Test-only scratch directories that clean up after themselves.

#![allow(dead_code)]

use std::fs;
use std::io;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A unique directory under the system temp dir, removed when dropped —
/// including while a panicking test unwinds.
pub struct TestDir {
    path: PathBuf,
    /// Set by [`keep`](Self::keep) — a teardown that must not delete its
    /// evidence.
    keep: bool,
}

impl TestDir {
    /// An empty directory named `<prefix>-<pid>-<n>` under
    /// `std::env::temp_dir()`.
    pub fn new(prefix: &str) -> TestDir {
        Self::new_in(&std::env::temp_dir(), prefix)
    }

    /// [`new`](Self::new) under `parent`, for tests that need a short path.
    pub fn new_in(parent: &Path, prefix: &str) -> TestDir {
        loop {
            let path = parent.join(format!(
                "{prefix}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            // Claim the name atomically; never adopt a leftover directory. The
            // mode is set by the `mkdir` itself, so the umask cannot leave the
            // directory open to other users.
            match create_private_atomic(&path) {
                Ok(()) => {
                    return TestDir { path, keep: false };
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create test dir {}: {e}", path.display()),
            }
        }
    }

    /// Removes the directory now, unless `HC_TUI_KEEP_TEST_DIRS` is set. For a
    /// `TestDir` in a static, which is never dropped: call it from an
    /// `atexit` handler. [`Drop`] does the same.
    pub fn cleanup(&self) {
        if self.keep {
            return;
        }
        if std::env::var_os("HC_TUI_KEEP_TEST_DIRS").is_some() {
            eprintln!("keeping test dir {}", self.path.display());
            return;
        }
        let _ = fs::remove_dir_all(&self.path);
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Keeps the directory when it drops.
    pub fn keep(&mut self) {
        self.keep = true;
    }
}

impl Deref for TestDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// `mkdir path` with mode `0o700` on Unix; fails with `AlreadyExists` rather
/// than adopting an existing directory.
fn create_private_atomic(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    fs::create_dir(path)
}

/// Creates `path` and any missing parents, tightening `path` to `0o700` on Unix.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Ensures `state`, `state/herdr-core`, and `state/herdr-core/<session>` exist
/// under `root` as private scratch directories.
pub fn create_private_state_dir(root: &Path, session: &str) -> io::Result<PathBuf> {
    let state_root = root.join("state");
    let herdr_core = state_root.join("herdr-core");
    let session_dir = herdr_core.join(session);
    create_private_dir(&state_root)?;
    create_private_dir(&herdr_core)?;
    create_private_dir(&session_dir)?;
    Ok(session_dir)
}
