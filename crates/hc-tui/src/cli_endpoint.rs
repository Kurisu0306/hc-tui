//! Endpoint-specific helpers and `--help` text for `cli`.

use std::ffi::OsString;
use std::sync::Arc;

use hc_proto::endpoint::{Endpoint, Env};

use crate::app::App;
use crate::chrome::ClientShellConfig;

/// Long help for `--help`.
pub fn help_text() -> String {
    format!(
        "\
hc-tui {}
Terminal UI for herdr-core (hc) — shared layout and terminal client.

Usage: hc-tui [OPTIONS]
       hc-tui import-herdr [--dry-run] [--from <session.json>] [--session <NAME>]

Options:
      --session <NAME>   Use session NAME (default: $HC_SESSION or \"default\")
      --remote <TARGET>  Connect to a remote or container core:
                         SSH (`ssh TARGET hc connect`, one shared login kept
                         10 minutes) or Docker (`docker://[user@]<container>`
                         via non-TTY `docker exec -i ... hc connect`)
  -h, --help             Print this help
  -V, --version          Print the version
      --skill            Print the Agent Skill manual for coding agents
      --upgrade          Run the official installer into this binary's
                         directory (HC_TUI_INSTALL_DIR overrides) to upgrade
                         to the latest release, then restart hc-tui; a
                         package-managed or dev build is refused instead

import-herdr brings a Herdr v1 session over to this core: the same spaces,
tabs and splits, a shell in each pane's directory, and each agent hibernated
until you wake it. --dry-run prints the plan and creates nothing. Run it
while Herdr is still open so titles and unsaved agent sessions are found.
What this core already has is left out, so it is safe to run again.

Default keys: Ctrl+B prefix — q detach · w workspace navigation ·
b sidebar · ? keybinds · Ctrl+B Ctrl+B literal ^B.
Herdr configuration supplies the prefix and bindings. Layout keys include
c new tab · v/- split · h/j/k/l focus · z zoom · r resize · x close.
Ctrl+G toggles keyboard lock. Herdr configuration can also bind custom commands.
Click the terminal-size notice to take control when another viewer may own the grid.
Everything else types into the focused terminal.",
        env!("CARGO_PKG_VERSION"),
    )
}

/// The one framed RPC connection every consumer on `endpoint` shares —
/// the watcher's refreshes, layout actions and background seen writes
/// all multiplex onto it (one transport, one `hello`): lazy like
/// `AttachConn`, single-flight, rebuilt once when the wire dies.
pub(crate) fn shared_rpc(
    endpoint: &Endpoint,
    program_override: &Option<OsString>,
    stats: Arc<hc_proto::stats::ConnStats>,
) -> hc_proto::watch::OpenRpc {
    hc_proto::client::shared_rpc_counted(endpoint.clone(), program_override.clone(), stats)
}

/// The hc terminal this client runs inside, verified against the
/// endpoint it talks to — derived from core's `client.rs::terminal_id`
/// (Apache-2.0): `HC_TERMINAL_ID` means nothing to another session's
/// core, so it counts only when `HC_TERMINAL_SOCKET` matches the
/// resolved LOCAL socket. A remote or Docker endpoint, a foreign socket,
/// or a bare `tN` on a different session never counts as self.
pub fn self_caller(env: &Env, endpoint: &Endpoint) -> Option<String> {
    let Endpoint::Local(local) = endpoint else {
        return None; // remote or container attach: never a local self
    };
    let socket = env
        .get(std::ffi::OsStr::new("HC_TERMINAL_SOCKET"))
        .map(std::ffi::OsString::as_os_str)?;
    if socket != local.socket.as_os_str() {
        return None; // a foreign session's socket
    }
    env.get(std::ffi::OsStr::new("HC_TERMINAL_ID"))
        .map(|id| id.to_string_lossy().into_owned())
        .filter(|id| !id.is_empty())
}

/// The one framed attach connection every attach on `endpoint`
/// multiplexes onto: an SSH remote's attaches share one ssh child, a
/// Docker endpoint's attaches share one `docker exec` child, and a
/// local's share one Unix socket — either way a burst of attaches costs
/// one transport and one `hello`. Watch and RPC stay on their own
/// connections either way.
pub(crate) fn shared_attach(
    endpoint: &Endpoint,
    program_override: &Option<OsString>,
) -> hc_proto::client::AttachConn {
    hc_proto::client::AttachConn::new(endpoint.clone(), program_override.clone())
}

/// Keys chrome preferences on the endpoint's own identity — the local core's
/// socket, or a remote/Docker target + session — so two endpoints never share
/// a preferences file.
pub(crate) fn apply_endpoint_shell(
    shell: ClientShellConfig,
    endpoint: &Endpoint,
    env: &Env,
) -> ClientShellConfig {
    match endpoint {
        Endpoint::Local(local) => shell.with_local_endpoint(env, &local.socket),
        Endpoint::Remote(remote) => {
            shell.with_remote_endpoint(env, &remote.target, &remote.session)
        }
        Endpoint::Docker(docker) => {
            shell.with_remote_endpoint(env, &docker.prefs_target(), &docker.session)
        }
    }
}

/// Applies endpoint-derived client settings (branch home probing, remote image
/// paste upload context, and `{machine}` opener target) to `app`.
pub(crate) fn apply_endpoint_app(app: &mut App, endpoint: &Endpoint, env: &Env) {
    // The branch probe's home rule: this client's own home, only when the
    // core runs on this machine (no lookup on the core's side).
    app.set_branch_home(match endpoint {
        Endpoint::Remote(_) | Endpoint::Docker(_) => None,
        Endpoint::Local(_) => env
            .get(std::ffi::OsStr::new("HOME"))
            .and_then(|home| home.to_str())
            .map(str::to_owned),
    });
    // `endpoint_accepts_local_images` client arms: a `--remote`
    // endpoint (SSH or Docker), or this client itself running inside an SSH session.
    app.set_image_paste_context(
        endpoint.is_remote(),
        env.get(std::ffi::OsStr::new("SSH_CONNECTION")).is_some()
            || env.get(std::ffi::OsStr::new("SSH_TTY")).is_some(),
    );
    app.set_remote_core_target(endpoint.remote_target());
}
