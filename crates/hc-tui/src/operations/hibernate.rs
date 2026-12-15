//! Hibernate and wake (see `crate::hibernate`). Hibernating notes how to
//! resume the agent on the terminal, then stops the agent's process and
//! leaves the pane's shell; waking types the resume command into it.
//! Neither is replayed: a failure reports what state the pane is in.
use super::rpc_actions::send_failure;
use super::*;
use crate::app::waiting_wire::base64_decode;
use crate::hibernate::{self, Hibernation, SessionSource};
use hc_proto::client::Client;
use hc_proto::terminal::{Terminal, TerminalParams};
use serde_json::json;
use std::time::Duration;

/// Per-call deadline for the lookups hibernating makes.
const OP: Duration = Duration::from_secs(5);
/// How long a stopped agent has to leave the foreground.
const STOP: Duration = Duration::from_secs(8);

async fn current(
    client: &Client,
    terminal: &str,
    created_ms: u64,
    what: &str,
) -> Result<Terminal, String> {
    let record = client
        .terminal_get(TerminalParams {
            terminal: terminal.into(),
            caller: None,
        })
        .await
        .map_err(|e| e.to_string())?;
    if record.created_ms != created_ms {
        return Err(format!("{what} target was replaced; reopen the menu"));
    }
    if record.state != "live" {
        return Err(format!("{what} unavailable: the terminal is not running"));
    }
    Ok(record)
}

/// One shell line on the terminal's machine: its exit code and stdout.
async fn exec(
    client: &Client,
    machine: Option<&str>,
    line: &str,
) -> Result<(Option<i64>, String), String> {
    let result = client
        .call_timeout(
            "machine.exec",
            Some(json!({"argv": ["sh", "-c", line], "on": machine, "timeout": OP.as_secs_f64()})),
            OP,
        )
        .await
        .map_err(|e| e.to_string())?;
    let stdout = result["stdout"]
        .as_str()
        .and_then(base64_decode)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    Ok((result["code"].as_i64(), stdout))
}

/// The session the agent in `record` is on, read on its own machine.
pub(super) async fn session(
    client: &Client,
    machine: Option<&str>,
    source: SessionSource,
) -> Result<Option<String>, String> {
    match source {
        SessionSource::ClaudeSessionFile { pid } => {
            let (_, home) = exec(client, machine, "printf %s \"$HOME\"").await?;
            let home = home.trim();
            if home.is_empty() {
                return Ok(None);
            }
            let path = format!("{}/.claude/sessions/{pid}.json", home.trim_end_matches('/'));
            let text = client
                .call_timeout(
                    "file.read",
                    Some(json!({"path": path, "on": machine, "limit": 8192})),
                    OP,
                )
                .await
                .ok()
                .and_then(|result| result.get("text")?.as_str().map(str::to_owned));
            Ok(text.and_then(|text| hibernate::claude_session(&text, pid)))
        }
        SessionSource::CodexOpenFiles { pid } => {
            let (_, files) = exec(client, machine, &hibernate::open_files_line(pid)).await?;
            Ok(hibernate::codex_session(&files))
        }
        SessionSource::AgyOpenFiles { pid } => {
            let (_, files) = exec(client, machine, &hibernate::open_files_line(pid)).await?;
            Ok(hibernate::agy_session(&files))
        }
    }
}

async fn label(client: &Client, terminal: &str, value: &str) -> Result<(), String> {
    client
        .call(
            "terminal.label",
            Some(json!({"terminal": terminal, "labels": {hibernate::LABEL: value}})),
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

pub(super) async fn hibernate(
    client: &Client,
    terminal: String,
    created_ms: u64,
    force: bool,
) -> Result<Outcome, String> {
    let record = current(client, &terminal, created_ms, "Hibernate").await?;
    if Hibernation::of(&record).is_some() {
        return Err("This pane is already hibernated".into());
    }
    let Some(agent) = hibernate::agent_of(&record) else {
        return Err("Hibernate unavailable: no agent hc-tui can resume runs in this pane".into());
    };
    let foreground = record.foreground.as_ref().map(|foreground| foreground.pid);
    let root = record.pid.map(i64::from);
    let Some(pid) = foreground.filter(|pid| *pid > 1 && Some(i64::from(*pid)) != root) else {
        // The agent is the terminal's own program: stopping it would end
        // the terminal and take the pane with it.
        return Err(
            "Hibernate unavailable: the agent is this terminal's own program, not one started from its shell"
                .into(),
        );
    };
    let busy = record
        .status
        .iter()
        .chain(record.records.values())
        .any(|status| matches!(status.state.as_str(), "working" | "blocked"));
    if busy && !force {
        return Err(
            "The agent is working or waiting for an answer; stop it before hibernating".into(),
        );
    }
    let machine = crate::project::machine_of(&terminal);
    let Some(source) = hibernate::session_source(agent, &record) else {
        return Err(format!(
            "Hibernate unavailable: hc-tui cannot find a {agent} session to resume"
        ));
    };
    let running = record
        .foreground
        .as_ref()
        .map_or(&[][..], |foreground| foreground.argv.as_slice());
    let Some(argv) = session(client, machine, source)
        .await?
        .and_then(|session| hibernate::resume_argv_like(agent, &session, running))
    else {
        return Err(format!(
            "Hibernate unavailable: the {agent} session could not be read, so it could not be resumed"
        ));
    };
    let title = record
        .status
        .as_ref()
        .map(|status| status.title.trim())
        .filter(|title| !title.is_empty())
        .or(Some(record.title.trim()).filter(|title| !title.is_empty()))
        .map(str::to_owned);
    let note = Hibernation {
        agent: agent.to_owned(),
        argv,
        title,
        since_ms: now_ms(),
    };
    // The note goes first: an agent stopped without one would have lost
    // its way back. While the agent still reports, the note is inert.
    label(client, &terminal, &note.encode()).await?;
    let stopped = exec(client, machine, &format!("kill -TERM {pid}")).await;
    if !matches!(stopped, Ok((Some(0), _))) {
        let _ = label(client, &terminal, "").await;
        return Err(
            "Hibernate failed: the agent could not be stopped; the pane is unchanged".into(),
        );
    }
    let deadline = tokio::time::Instant::now() + STOP;
    loop {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let now = current(client, &terminal, created_ms, "Hibernate").await?;
        if now.foreground.as_ref().map(|foreground| foreground.pid) != Some(pid) {
            return Ok(Outcome::Done);
        }
        if tokio::time::Instant::now() >= deadline {
            // Still running: it keeps its row (a reporting agent is never
            // shown hibernated) and the note stays for when it exits.
            return Err("The agent has not stopped yet; it hibernates when it exits".into());
        }
    }
}

pub(super) async fn wake(
    client: &Client,
    terminal: String,
    created_ms: u64,
) -> Result<Outcome, String> {
    let record = current(client, &terminal, created_ms, "Wake").await?;
    let Some(note) = Hibernation::noted(&record) else {
        return Err("This pane is not hibernated".into());
    };
    if Hibernation::of(&record).is_none() {
        // An agent was started in the pane by hand: the note is stale.
        label(client, &terminal, "").await?;
        return Err("An agent is already running in this pane".into());
    }
    let shell_in_front = record
        .foreground
        .as_ref()
        .is_none_or(|foreground| Some(i64::from(foreground.pid)) == record.pid.map(i64::from));
    if !shell_in_front {
        return Err("A program is running in this pane; wake it once the shell is free".into());
    }
    decline_shell_update(client, &terminal).await?;
    client
        .call(
            "terminal.send",
            Some(json!({"terminal": terminal, "text": note.line()})),
        )
        .await
        .map_err(send_failure)?;
    label(client, &terminal, "").await?;
    Ok(Outcome::Done)
}

/// Whether the pane's shell is stopped at oh-my-zsh's update question.
async fn asks_to_update(client: &Client, terminal: &str) -> bool {
    client
        .terminal_read(hc_proto::terminal::ReadParams {
            terminal: terminal.to_owned(),
            lines: 0,
            caller: None,
        })
        .await
        .is_ok_and(|screen| hibernate::asks_to_update(&screen.text))
}

/// A shell that is asking whether to update oh-my-zsh takes the next key as
/// its answer, so the resume line would lose its first character. Say no
/// first — waking is not the moment to update — and wait for the prompt.
/// A core that cannot read the screen or press a key is left as it was.
async fn decline_shell_update(client: &Client, terminal: &str) -> Result<(), String> {
    if ["terminal.read", "terminal.keys"]
        .iter()
        .any(|method| client.explain_unavailable(method).is_some())
        || !asks_to_update(client, terminal).await
    {
        return Ok(());
    }
    client
        .call(
            "terminal.keys",
            Some(json!({"terminal": terminal, "keys": ["n"]})),
        )
        .await
        .map_err(|e| e.to_string())?;
    for _ in 0..15 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if !asks_to_update(client, terminal).await {
            return Ok(());
        }
    }
    Err(
        "The pane's shell is still asking whether to update oh-my-zsh; answer it, then wake again"
            .into(),
    )
}
