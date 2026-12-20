//! A Docker endpoint pinned by `resolve()` while the Docker config says
//! `staging`, whose config can change afterwards.

use hc_proto::endpoint::{self, Endpoint};
use std::path::{Path, PathBuf};

/// A Docker config whose `currentContext` can change after resolution.
#[derive(Default)]
pub struct MovingConfig(std::sync::Mutex<String>);

impl endpoint::Platform for MovingConfig {
    fn run_user_dir(&self) -> Option<PathBuf> {
        None
    }

    fn read_file(&self, _path: &Path) -> std::io::Result<String> {
        let context = self.0.lock().unwrap().clone();
        Ok(format!(r#"{{"currentContext":"{context}"}}"#))
    }
}

impl MovingConfig {
    /// `docker context use <name>` in another terminal.
    pub fn use_context(&self, name: &str) {
        *self.0.lock().unwrap() = name.into();
    }
}

/// A `docker://` endpoint resolved while `config` says `staging`.
pub fn pinned_ep(target: &str, session: &str, config: &MovingConfig) -> Endpoint {
    config.use_context("staging");
    let env: endpoint::Env = [("HOME", "/home/user")]
        .iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    let ep = endpoint::resolve(&env, Some(session.as_ref()), Some(target), config).unwrap();
    assert!(matches!(&ep, Endpoint::Docker(d) if d.context.as_deref() == Some("staging")));
    ep
}
