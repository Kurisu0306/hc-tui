//! Refuses to start hc-tui inside a terminal of the core it would connect
//! to. The inner client would render the pane it runs in, fight the outer
//! client for that terminal's size, and the chain has no end.

use std::ffi::OsStr;

use hc_proto::endpoint::{Endpoint, Env};

use crate::cli::self_caller;

/// Set to any non-empty value to start a nested client on purpose.
pub const ALLOW_ENV: &str = "HC_TUI_ALLOW_NESTED";

/// `Err(message)` when this process runs inside a terminal of the core
/// that `endpoint` names. A remote or Docker endpoint, another session's
/// socket and `HC_TUI_ALLOW_NESTED` never count as nesting.
pub fn check(env: &Env, endpoint: &Endpoint) -> Result<(), String> {
    let allowed = env
        .get(OsStr::new(ALLOW_ENV))
        .is_some_and(|value| !value.is_empty());
    match self_caller(env, endpoint) {
        Some(terminal) if !allowed => Err(format!(
            "hc-tui is already running inside hc terminal {terminal}; nesting is blocked. \
             Detach first, or set {ALLOW_ENV}=1 to start a nested client anyway."
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hc_proto::endpoint::{Local, Remote};
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn env_with(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }

    fn local(socket: &str) -> Endpoint {
        Endpoint::Local(Local {
            session: "scratch".into(),
            socket: PathBuf::from(socket),
            holder_socket: PathBuf::from(format!("{socket}.holder.sock")),
            state: PathBuf::from("/scratch/state"),
            config: PathBuf::from("/scratch/config.toml"),
        })
    }

    const INSIDE: &[(&str, &str)] = &[
        ("HC_TERMINAL_ID", "t7"),
        ("HC_TERMINAL_SOCKET", "/run/scratch/hc.sock"),
    ];

    /// The recursion case: the client would attach to the core that
    /// hosts the terminal it runs in.
    #[test]
    fn refuses_inside_a_terminal_of_the_same_core() {
        let message = check(&env_with(INSIDE), &local("/run/scratch/hc.sock")).unwrap_err();
        assert!(message.contains("already running inside"), "{message}");
        assert!(message.contains(ALLOW_ENV), "{message}");
    }

    /// A plain shell has no terminal id: the normal start must work.
    #[test]
    fn allows_outside_any_hc_terminal() {
        assert!(check(&env_with(&[]), &local("/run/scratch/hc.sock")).is_ok());
    }

    /// Another session's core is a different terminal set: no recursion.
    #[test]
    fn allows_a_different_session() {
        assert!(check(&env_with(INSIDE), &local("/run/other/hc.sock")).is_ok());
    }

    /// `--remote host-b` from a local pane views another machine.
    #[test]
    fn allows_a_remote_endpoint() {
        let remote = Endpoint::Remote(Remote {
            target: "host-b".into(),
            session: "scratch".into(),
        });
        assert!(check(&env_with(INSIDE), &remote).is_ok());
    }

    /// `--remote docker://...` from a host `hc` pane connects into a container.
    #[test]
    fn allows_a_docker_endpoint() {
        let docker = Endpoint::Docker(hc_proto::endpoint::Docker {
            container: "dev-box".into(),
            user: Some("alice".into()),
            session: "scratch".into(),
            context: None,
        });
        assert!(check(&env_with(INSIDE), &docker).is_ok());
    }

    /// The escape hatch for a deliberate nested client.
    #[test]
    fn override_variable_allows_nesting() {
        let mut env = env_with(INSIDE);
        env.insert(ALLOW_ENV.into(), "1".into());
        assert!(check(&env, &local("/run/scratch/hc.sock")).is_ok());
    }

    /// An empty value is unset, as for `HC_TUI_INSTALL_DIR`.
    #[test]
    fn empty_override_does_not_allow_nesting() {
        let mut env = env_with(INSIDE);
        env.insert(ALLOW_ENV.into(), "".into());
        assert!(check(&env, &local("/run/scratch/hc.sock")).is_err());
    }
}
