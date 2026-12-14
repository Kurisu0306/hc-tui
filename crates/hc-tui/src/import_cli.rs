//! `hc-tui import-herdr`: bring a Herdr v1 session over to hc
//! (`crate::import_v1`). It reads v1's `session.json`, asks the running v1
//! server and the agents' processes for what the file does not hold,
//! prints what it will create, and — unless `--dry-run` — creates it on
//! the session's core. It never starts a core and never starts an agent.

use crate::import_v1::{self, Plan, Session};
use hc_proto::endpoint::{Env, Platform};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Parsed `import-herdr` options.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImportOptions {
    /// hc session to import into (`--session`).
    pub session: Option<OsString>,
    /// v1 session file (`--from`); v1's own `session.json` by default.
    pub from: Option<PathBuf>,
    /// A saved `herdr pane list` (`--panes`) instead of asking v1.
    pub panes: Option<PathBuf>,
    /// Print the plan and create nothing.
    pub dry_run: bool,
    /// Do not ask the running v1 server or look at processes.
    pub no_live: bool,
}

/// Parses the arguments after `import-herdr`.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<ImportOptions, String> {
    let mut options = ImportOptions::default();
    let mut args = args.into_iter();
    let value = |flag: &str, args: &mut dyn Iterator<Item = String>| {
        args.next().ok_or_else(|| format!("{flag} needs a value"))
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry-run" => options.dry_run = true,
            "--no-live" => options.no_live = true,
            "--session" => options.session = Some(value("--session", &mut args)?.into()),
            "--from" => options.from = Some(value("--from", &mut args)?.into()),
            "--panes" => options.panes = Some(value("--panes", &mut args)?.into()),
            other => return Err(format!("unexpected argument '{other}' for import-herdr")),
        }
    }
    Ok(options)
}

fn read_session(path: &Path) -> Result<Session, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read the Herdr session {}: {e}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("{} is not a Herdr session: {e}", path.display()))
}

/// The name of the repository `directory` is in — v1 names a workspace
/// for its repository, not for the folder it was opened in.
fn repository_name(directory: &str) -> Option<String> {
    let output = std::process::Command::new("git")
        .args(["-C", directory, "rev-parse", "--show-toplevel"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let root = String::from_utf8(output.stdout).ok()?;
    let root = root.trim().trim_end_matches('/');
    root.rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// `herdr pane list` from the running v1 server, when there is one.
fn ask_v1() -> Option<serde_json::Value> {
    let output = std::process::Command::new("herdr")
        .args(["pane", "list"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| serde_json::from_slice(&output.stdout).ok())?
}

/// The plan for `options`, plus notes about what could not be asked.
pub fn build_plan(options: &ImportOptions, env: &Env) -> Result<(Plan, Vec<String>), String> {
    let from = options
        .from
        .clone()
        .unwrap_or_else(|| crate::config::config_dir().join("session.json"));
    let mut plan = import_v1::plan(&read_session(&from)?);
    plan.name_spaces(repository_name);
    let mut notes = Vec::new();
    if options.no_live {
        return Ok((plan, notes));
    }
    let listing = match &options.panes {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))
                .and_then(|text| {
                    serde_json::from_str(&text).map_err(|e| {
                        format!("{} is not `herdr pane list` output: {e}", path.display())
                    })
                })?,
        ),
        None => ask_v1(),
    };
    match listing {
        Some(listing) => plan.apply_pane_list(&listing),
        None => notes.push(
            "Herdr is not running (`herdr pane list` gave nothing): pane titles are not imported, \
             and an agent with no saved session is imported as a shell."
                .into(),
        ),
    }
    if let Some(home) = env.get(std::ffi::OsStr::new("HOME")) {
        let home = PathBuf::from(home);
        plan.discover_sessions(|pane, agent| import_v1::session_from_processes(pane, agent, &home));
    }
    Ok((plan, notes))
}

/// Runs the import and returns what to print. What the core already has
/// is left out, so running it again only adds what is new.
pub async fn run(
    options: &ImportOptions,
    env: &Env,
    platform: &dyn Platform,
) -> Result<String, String> {
    let (mut plan, mut notes) = build_plan(options, env)?;
    if plan.spaces.is_empty() {
        return Err("the Herdr session has no panes to import".into());
    }
    let endpoint = hc_proto::endpoint::resolve(env, options.session.as_deref(), None, platform)
        .map_err(|e| format!("endpoint: {e}"))?;
    let client = hc_proto::client::Client::connect(&endpoint, None).await;
    let present = match &client {
        Ok(client) => crate::operations::import::present(client).await?,
        Err(_) if options.dry_run => {
            notes.push(
                "no core answers for this session: this is the whole Herdr session, not only what is missing here."
                    .into(),
            );
            Default::default()
        }
        Err(e) => {
            return Err(format!(
                "no core answers for this session ({e}); start hc-tui once or run `hc server start`, then import again"
            ));
        }
    };
    let skipped = plan.retain_missing(&present);
    let mut out = String::new();
    if skipped > 0 {
        notes.push(format!(
            "{skipped} agent sessions are already on this core and were left out."
        ));
    }
    if plan.spaces.is_empty() {
        out.push_str(
            "everything in the Herdr session is already on this core; nothing to import\n",
        );
    } else {
        out.push_str(&plan.describe());
    }
    for note in notes {
        out.push_str(&format!("note: {note}\n"));
    }
    if options.dry_run {
        out.push_str("dry run: nothing was created\n");
        return Ok(out);
    }
    let (Ok(client), false) = (client, plan.spaces.is_empty()) else {
        return Ok(out);
    };
    let imported = crate::operations::import::import(&client, &plan, &present).await?;
    out.push_str(&format!(
        "imported {} spaces, {} tabs and {} panes ({} hibernated agents). Open hc-tui to see them; \
         wake an agent from its row's menu once its Herdr pane is closed.\n",
        imported.spaces,
        imported.tabs,
        imported.terminals.len(),
        imported.hibernated
    ));
    Ok(out)
}
