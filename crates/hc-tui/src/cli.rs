//! Command-line front end: `--session`, `--remote`, `--help`,
//! `--version`, then the current-thread application over the resolved
//! endpoint. Help and version answer before anything connects.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use hc_proto::endpoint::{self, Endpoint, Env, Platform};
use hc_proto::watch::{WatchParams, Watcher};

use crate::app::{App, HostOutput, OpenAttach, Probe};

/// What the command line asked for.
pub enum Action {
    /// Print help; never connects.
    Help,
    /// Print the version; never connects.
    Version,
    /// Run the official installer to upgrade; never connects.
    Upgrade,
    /// Run the client.
    Run(Options),
    /// `import-herdr`: bring a Herdr v1 session over, then exit.
    ImportHerdr(crate::import_cli::ImportOptions),
}

/// Parsed run options.
pub struct Options {
    /// Session name argument (`--session`, else `HC_SESSION`/default).
    pub session: Option<OsString>,
    /// SSH target (`--remote`); a local endpoint when `None`.
    pub remote: Option<String>,
}

/// Parses `args` (the program's argv tail). Errors are user-facing.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Action, String> {
    let mut options = Options {
        session: None,
        remote: None,
    };
    let mut args = args.into_iter().peekable();
    if args.peek().map(String::as_str) == Some("import-herdr") {
        args.next();
        return crate::import_cli::parse(args).map(Action::ImportHerdr);
    }
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Action::Help),
            "-V" | "--version" => return Ok(Action::Version),
            "--upgrade" => return Ok(Action::Upgrade),
            "--session" => {
                let Some(value) = args.next() else {
                    return Err("--session needs a value".into());
                };
                options.session = Some(value.into());
            }
            "--remote" => {
                let Some(value) = args.next() else {
                    return Err("--remote needs a value".into());
                };
                options.remote = Some(value);
            }
            other if other.starts_with("--session=") => {
                options.session = Some(other["--session=".len()..].into());
            }
            other if other.starts_with("--remote=") => {
                options.remote = Some(other["--remote=".len()..].into());
            }
            other => return Err(format!("unexpected argument '{other}'")),
        }
    }
    Ok(Action::Run(options))
}

/// Version line for `--version`.
pub fn version_text() -> String {
    format!("hc-tui {}", crate::build_info::display_version())
}

/// The documented installer one-liner — the same URL `docs/install.md`
/// publishes. Kept in one constant so `--upgrade` and the notice text
/// can't drift apart.
pub const INSTALL_COMMAND: &str = "curl -fsSL https://followcat.github.io/hc-tui/install.sh | sh";

/// `hc-tui --upgrade`: a user-invoked network action, not a background
/// call — the official installer runs with stdio inherited so its
/// progress shows, and the exit code propagates. A package-managed
/// install or dev build is refused before anything runs (issue #44);
/// an explicit `HC_TUI_INSTALL_DIR` is the user's own choice.
pub fn upgrade() -> std::process::ExitCode {
    let configured = std::env::var_os("HC_TUI_INSTALL_DIR");
    let source = crate::install_source::current(|key| std::env::var_os(key));
    let dir = crate::update_install::upgrade_install_dir(configured.as_deref(), None);
    let code = upgrade_with(&source, configured.as_deref(), dir, &run_installer);
    if code == 0 {
        println!("restart hc-tui to use the new version");
    }
    std::process::ExitCode::from(code)
}

/// The `--upgrade` decision, with the installer injected so tests never
/// spawn it. An explicit non-empty `HC_TUI_INSTALL_DIR` runs as asked; a
/// managed or dev-build binary refuses with its own command; a direct
/// install upgrades `direct_dir`, the running binary's directory.
pub fn upgrade_with(
    source: &crate::install_source::InstallSource,
    configured_dir: Option<&std::ffi::OsStr>,
    direct_dir: Option<PathBuf>,
    run: &dyn Fn(Option<PathBuf>) -> u8,
) -> u8 {
    if configured_dir.is_some_and(|dir| !dir.is_empty()) {
        return run(None);
    }
    if let Some(refusal) = source.refusal() {
        eprintln!("{refusal}");
        return 1;
    }
    run(direct_dir)
}

/// Run the official installer with stdio inherited, optionally into
/// `dir` (`HC_TUI_INSTALL_DIR`); its exit code propagates.
fn run_installer(dir: Option<PathBuf>) -> u8 {
    let mut command = std::process::Command::new("sh");
    command
        .args(["-c", INSTALL_COMMAND])
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    if let Some(dir) = dir {
        command.env("HC_TUI_INSTALL_DIR", dir);
    }
    match command.status() {
        Ok(status) => status
            .code()
            .map_or(1, |code| u8::try_from(code).unwrap_or(1)),
        Err(e) => {
            eprintln!("error: upgrade: {e}");
            1
        }
    }
}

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
      --remote <TARGET>  Connect over SSH: `ssh TARGET hc connect`; one
                         shared login and one attach connection per
                         target (login kept 10 minutes)
  -h, --help             Print this help
  -V, --version          Print the version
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
fn shared_rpc(
    endpoint: &Endpoint,
    ssh: &Option<OsString>,
    stats: Arc<hc_proto::stats::ConnStats>,
) -> hc_proto::watch::OpenRpc {
    hc_proto::client::shared_rpc_counted(endpoint.clone(), ssh.clone(), stats)
}

/// The hc terminal this client runs inside, verified against the
/// endpoint it talks to — derived from core's `client.rs::terminal_id`
/// (Apache-2.0): `HC_TERMINAL_ID` means nothing to another session's
/// core, so it counts only when `HC_TERMINAL_SOCKET` matches the
/// resolved LOCAL socket. A remote endpoint, a foreign socket, or a
/// bare `tN` on a different session never counts as self.
pub fn self_caller(env: &Env, endpoint: &Endpoint) -> Option<String> {
    let Endpoint::Local(local) = endpoint else {
        return None; // remote attach: never a local self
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
/// multiplexes onto: a remote's attaches share one ssh child, a
/// local's share one Unix socket — either way a burst of attaches
/// costs one transport and one `hello`. Watch and RPC stay on their
/// own connections either way.
fn shared_attach(endpoint: &Endpoint, ssh: &Option<OsString>) -> hc_proto::client::AttachConn {
    hc_proto::client::AttachConn::new(endpoint.clone(), ssh.clone())
}

/// Builds the app over the endpoint's real connections and runs it
/// until detach. Errors are user-facing strings — a failure leaves the
/// terminal restored by the caller's guard.
pub async fn run(endpoint: &Endpoint, env: &Env) -> Result<Option<PathBuf>, String> {
    // The user's herdr config drives prefix + keybindings, read-only.
    let config_path = crate::config::config_path();
    let loaded = crate::config::load(&config_path);
    let live = loaded.config.live_keybinds();
    let shell = crate::chrome::ClientShellConfig::from_config(
        &loaded.config,
        None,
        crate::config::config_diagnostic_summary(&loaded.diagnostics),
        config_path,
    );
    // Chrome preferences key on the endpoint's own identity — the
    // local core's socket, or a remote's target + session — so two
    // endpoints never share a file.
    let shell = match endpoint {
        Endpoint::Local(local) => shell.with_local_endpoint(env, &local.socket),
        Endpoint::Remote(remote) => {
            shell.with_remote_endpoint(env, &remote.target, &remote.session)
        }
    };
    let params = WatchParams {
        traversal: Some(crate::project::agent_traversal),
        ..WatchParams::default()
    };
    // One framed RPC wire: the watcher's refreshes and the operations
    // + seen workers' calls all ride clones of this single opener.
    let ssh: Option<OsString> = None;
    let rpc_stats = Arc::new(hc_proto::stats::ConnStats::default());
    let sub_stats = Arc::new(hc_proto::stats::ConnStats::default());
    let rpc = shared_rpc(endpoint, &ssh, Arc::clone(&rpc_stats));
    let sub =
        hc_proto::watch::subscription_opener(endpoint, ssh.as_deref(), Arc::clone(&sub_stats));
    let watcher = Watcher::with_openers(rpc.clone(), sub, params);
    let caller = self_caller(env, endpoint);
    let attach_conn = shared_attach(endpoint, &ssh);
    let attach_for_diag = attach_conn.clone();
    let open: OpenAttach = Arc::new(move |params| {
        let conn = attach_conn.clone();
        let caller = caller.clone();
        Box::pin(async move {
            let mut params = params;
            // The verified local caller tags every attach — the core
            // refuses a terminal attaching to itself, so no nested
            // hc-tui can echo its own output back.
            params.caller = caller;
            // Every attach rides the one framed connection — remote or
            // local, a burst of attaches shares one transport + `hello`.
            conn.attach(&params).await
        })
    });
    let mouse_capture = shell.mouse_capture;
    let probe = Arc::new(Probe {
        publish_panes: crate::diag::requested(env),
        ..Probe::default()
    });
    let mut app = App::new(watcher, open, live, shell, Arc::clone(&probe));

    app.set_operations(rpc);
    // Git details for cores that supply none: asked of each terminal's
    // own machine through the core. `HC_TUI_NO_GIT_PROBE` turns it off.
    app.set_git_probe(
        env.get(std::ffi::OsStr::new("HC_TUI_NO_GIT_PROBE"))
            .is_none(),
    );
    // `endpoint_accepts_local_images` client arms: a `--remote`
    // endpoint, or this client itself running inside an SSH session.
    app.set_image_paste_context(
        matches!(endpoint, Endpoint::Remote(_)),
        env.get(std::ffi::OsStr::new("SSH_CONNECTION")).is_some()
            || env.get(std::ffi::OsStr::new("SSH_TTY")).is_some(),
    );

    // Guard declared before the terminal: the terminal drops first,
    // the guard restores raw mode/modes/cursor last — on success,
    // error and panic paths alike.
    let mut guard =
        crate::term::TermGuard::enter(mouse_capture).map_err(|e| format!("terminal setup: {e}"))?;
    // From here on every host write rides the ordered output queue, so a
    // host that stops reading its pty (code-server does) never blocks the
    // loop. A failed start leaves writes going straight to stdout.
    let _ = crate::host_out::start();
    let backend = crate::ansi::AnsiBackend::new(HostOutput::new(
        crate::host_out::stdout(),
        Arc::clone(&probe),
    ));
    let mut terminal = ratatui::Terminal::new(backend).map_err(|e| format!("terminal: {e}"))?;
    // The single reader owns stdin: user input and the host's query
    // replies share it — write the queries first so the reader decodes
    // replies from its armed reply windows, never as keys.
    let cell_query = crate::host::send_theme_query().map_err(|e| format!("theme query: {e}"))?;
    let mut reader =
        crate::reader::spawn_reader(256, mouse_capture, true, cell_query, Arc::clone(&probe))
            .map_err(|e| format!("input reader: {e}"))?;
    app.set_host_facts(crate::host::unprobed_facts());
    app.set_host_erase_byte(guard.erase_byte());
    // Host-mode control writes (keyboard pop/push) go through the real
    // stdout; the default sink is inert for tests.
    let input_control = reader.host_control();
    let control_probe = Arc::clone(&probe);
    app.set_host_control(Box::new(move |bytes| {
        use std::io::Write;
        let mut out = HostOutput::new(crate::host_out::stdout(), Arc::clone(&control_probe));
        out.write_all(bytes).and_then(|()| out.flush())?;
        input_control.written(bytes);
        Ok(())
    }));
    // The install channel gates in-place upgrades: a package-managed
    // or dev-build binary never gets `↵ update` (issue #44).
    app.set_install_source(crate::install_source::current(|key| {
        env.get(std::ffi::OsStr::new(key)).map(OsString::from)
    }));
    // Terminal setup has succeeded — a run with no terminal already
    // failed above and starts nothing. Kick the one-shot local core
    // start; its report lands as a notice only when it fails.
    app.set_core_start(crate::core_start::kick(endpoint, env));
    // The sanctioned one-off release check: one curl HEAD, bounded and
    // silent — `update.version_check = false` or HC_TUI_NO_UPDATE_CHECK
    // disarm it before anything spawns.
    // A fork build never asks: upstream's releases are not its own, and
    // installing one would drop the fork's changes.
    app.set_update_check(crate::update_check::kick(
        env,
        loaded.config.update.version_check && crate::build_info::fork_version().is_none(),
    ));
    let diag = crate::diag::Diag::start(
        env,
        crate::diag::Sources::new(
            Arc::clone(&probe),
            endpoint,
            sub_stats,
            rpc_stats,
            attach_for_diag,
        ),
    );
    let result = app
        .run(&mut terminal, &mut reader.ui, &mut reader.replies)
        .await;
    let restart = app.take_restart();
    if let Some(diag) = diag {
        diag.finish();
    }
    reader.stop();
    let _ = guard.writer().flush();
    result.map_err(|e| e.to_string())?;
    if let Some(error) = app.failure() {
        return Err(error.to_string());
    }
    if let Some(error) = reader.failure() {
        return Err(format!("input reader: {error}"));
    }
    Ok(restart)
}

/// Resolves `--remote`/`--session` to an endpoint and runs the client.
pub async fn run_options(
    options: &Options,
    env: &Env,
    platform: &dyn Platform,
) -> Result<Option<PathBuf>, String> {
    let endpoint = endpoint::resolve(
        env,
        options.session.as_deref(),
        options.remote.as_deref(),
        platform,
    )
    .map_err(|e| format!("endpoint: {e}"))?;
    run(&endpoint, env).await
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
