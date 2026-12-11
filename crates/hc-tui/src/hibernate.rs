// The resume table is derived from the Kurisu0306/herdr fork's
// src/agent_resume.rs (Apache-2.0).
//! Hibernating an agent pane: stop the agent, keep the pane.
//!
//! A pane hc-tui creates is a shell, and the agent runs inside it. To
//! hibernate, hc-tui notes how to resume the agent's session, stops the
//! agent and leaves the shell — the pane keeps its place, its directory and
//! its scrollback, and costs one idle shell. Waking types the resume command
//! into that shell.
//!
//! The note is the `herdr.hibernated` label on the terminal: the core keeps
//! labels across restarts and shows them to every client, so a hibernated
//! pane stays hibernated wherever it is looked at. This module is the pure
//! half — the label's format, which agents can be resumed and how, and how a
//! live agent's session is read. `operations` owns the calls.

use hc_proto::terminal::Terminal;
use serde::{Deserialize, Serialize};

/// The label a hibernated pane's terminal carries.
pub(crate) const LABEL: &str = "herdr.hibernated";

/// What a hibernated pane remembers, as the label's JSON value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Hibernation {
    /// The agent's name, as the agents list shows it (`claude`, `codex`).
    pub agent: String,
    /// The command that resumes the session. A bare command name first:
    /// waking types it into the pane's shell.
    pub argv: Vec<String>,
    /// The session's title when it was hibernated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// When it was hibernated, Unix milliseconds.
    #[serde(default)]
    pub since_ms: u64,
}

impl Hibernation {
    pub(crate) fn encode(&self) -> String {
        serde_json::to_string(self).expect("a hibernation note is plain JSON")
    }

    /// The note on `term`, whether or not an agent has since been started
    /// in the pane by hand.
    pub(crate) fn noted(term: &Terminal) -> Option<Hibernation> {
        let note: Hibernation = serde_json::from_str(term.labels.get(LABEL)?).ok()?;
        (!note.argv.is_empty() && !note.argv[0].is_empty()).then_some(note)
    }

    /// The note on `term` while it holds: the pane is live and nothing in
    /// it reports a status. An agent started by hand takes the row back.
    pub(crate) fn of(term: &Terminal) -> Option<Hibernation> {
        if term.state != "live" || term.status.is_some() || !term.records.is_empty() {
            return None;
        }
        Hibernation::noted(term)
    }

    /// The line waking types into the shell.
    pub(crate) fn line(&self) -> String {
        shell_line(&self.argv)
    }
}

/// The agents hc-tui knows how to resume, by the name a session reports
/// (`status.app`) or the program's own name.
pub(crate) fn resumable_agent(name: &str) -> Option<&'static str> {
    let name = name.trim().to_ascii_lowercase();
    let name = name.rsplit('/').next().unwrap_or(&name);
    Some(match name {
        "claude" | "claude-code" => "claude",
        "codex" | "codex-cli" => "codex",
        "copilot" | "github-copilot" => "copilot",
        "devin" => "devin",
        "droid" => "droid",
        "kimi" => "kimi",
        "hermes" => "hermes",
        "opencode" | "open-code" => "opencode",
        "qodercli" => "qodercli",
        "qwen" => "qwen",
        "kilo" => "kilo",
        "cursor" | "cursor-agent" => "cursor",
        "grok" => "grok",
        "pi" => "pi",
        "omp" => "omp",
        _ => return None,
    })
}

/// The agent running in `term`: the reported application first, then the
/// foreground program's name. `None` when it is not one hc-tui can resume.
pub(crate) fn agent_of(term: &Terminal) -> Option<&'static str> {
    let reported = term
        .status
        .iter()
        .chain(term.records.values())
        .map(|status| status.app.as_str())
        .find_map(resumable_agent);
    reported.or_else(|| {
        let foreground = term.foreground.as_ref()?;
        resumable_agent(&foreground.name)
            .or_else(|| foreground.argv.first().and_then(|arg| resumable_agent(arg)))
    })
}

/// A session reference is typed into a shell: it must be a plain token.
fn plain_session(session: &str) -> bool {
    !session.is_empty()
        && session.len() <= 512
        && !session.starts_with('-')
        && session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
}

/// The command that resumes `session` of `agent`.
pub(crate) fn resume_argv(agent: &str, session: &str) -> Option<Vec<String>> {
    if !plain_session(session) {
        return None;
    }
    let id = session.to_owned();
    let argv: Vec<String> = match agent {
        "claude" => vec!["claude".into(), "--resume".into(), id],
        "codex" => vec!["codex".into(), "resume".into(), id],
        "copilot" => vec!["copilot".into(), format!("--resume={id}")],
        "devin" => vec!["devin".into(), "--resume".into(), id],
        "droid" => vec!["droid".into(), "--resume".into(), id],
        "kimi" => vec!["kimi".into(), "--session".into(), id],
        "hermes" => vec!["hermes".into(), "--resume".into(), id],
        "opencode" => vec!["opencode".into(), "--session".into(), id],
        "qodercli" => vec!["qodercli".into(), "--resume".into(), id],
        "qwen" => vec!["qwen".into(), "--resume".into(), id],
        "kilo" => vec!["kilo".into(), "--session".into(), id],
        "cursor" => vec!["cursor-agent".into(), "--resume".into(), id],
        "grok" => vec!["grok".into(), "--resume".into(), id],
        "pi" => vec!["pi".into(), "--session".into(), id],
        "omp" => vec!["omp".into(), format!("--resume={id}")],
        _ => return None,
    };
    Some(argv)
}

/// How a live agent's session is found on its machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SessionSource {
    /// Claude Code writes `~/.claude/sessions/<pid>.json` for each process.
    ClaudeSessionFile { pid: i32 },
    /// Codex keeps its session's rollout file open.
    CodexOpenFiles { pid: i32 },
}

/// Where to read the session of the agent running in `term`. `None` for an
/// agent whose session hc-tui cannot find: it is not hibernated, because it
/// could not be woken.
pub(crate) fn session_source(agent: &str, term: &Terminal) -> Option<SessionSource> {
    let pid = term.foreground.as_ref()?.pid;
    match agent {
        "claude" => Some(SessionSource::ClaudeSessionFile { pid }),
        "codex" => Some(SessionSource::CodexOpenFiles { pid }),
        _ => None,
    }
}

/// The session id in a Claude Code session file, when the file is this
/// process's. Nothing else in the file is kept.
pub(crate) fn claude_session(text: &str, pid: i32) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    if value.get("pid")?.as_i64()? != i64::from(pid) {
        return None;
    }
    let session = value.get("sessionId")?.as_str()?;
    plain_session(session).then(|| session.to_owned())
}

/// The command listing a process's open files, one path per line where the
/// platform allows. Linux reads `/proc`; elsewhere `lsof` names them.
pub(crate) fn open_files_line(pid: i32) -> String {
    format!("ls -l /proc/{pid}/fd 2>/dev/null || lsof -a -p {pid} -Fn 2>/dev/null")
}

/// The session id of a Codex process from the files it holds open. Each
/// thread writes `rollout-<timestamp>-<session>.jsonl`; a session that was
/// resumed continues in `rollout-<timestamp>-<session>_<segment>.jsonl`.
/// Helper threads open plain files of their own, so a resumed file names
/// the session the process is on; with none, it is the earliest file.
pub(crate) fn codex_session(open_files: &str) -> Option<String> {
    const STAMP: usize = "2026-01-02T03-04-05".len();
    const UUID: usize = 36;
    fn is_uuid(text: &str) -> bool {
        text.len() == UUID
            && text.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            })
    }
    open_files
        .split(|c: char| c.is_whitespace())
        .filter_map(|word| {
            let name = word.rsplit('/').next()?;
            let rest = name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
            let stamp = rest.get(..STAMP)?;
            let ids = rest.get(STAMP..)?.strip_prefix('-')?;
            let session = ids.get(..UUID)?;
            let resumed = match ids.get(UUID..)? {
                "" => false,
                // Anything else after the session id is not a rollout name.
                segment if is_uuid(segment.strip_prefix('_')?) => true,
                _ => return None,
            };
            (is_uuid(session) && stamp.as_bytes()[10] == b'T').then_some((!resumed, stamp, session))
        })
        .min()
        .map(|(_, _, session)| session.to_owned())
}

/// `argv` as one POSIX shell line. Plain words stay bare so the line reads
/// as the user would type it; anything else is single-quoted.
pub(crate) fn shell_line(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| {
            let plain = !arg.is_empty()
                && arg.bytes().all(|b| {
                    b.is_ascii_alphanumeric()
                        || matches!(
                            b,
                            b'-' | b'_' | b'.' | b'/' | b':' | b'=' | b'@' | b'+' | b','
                        )
                });
            if plain {
                arg.clone()
            } else {
                format!("'{}'", arg.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::fixture::{agent, term};
    use hc_proto::terminal::Foreground;

    fn note() -> Hibernation {
        Hibernation {
            agent: "claude".into(),
            argv: vec!["claude".into(), "--resume".into(), "abc-123".into()],
            title: Some("fix the parser".into()),
            since_ms: 42,
        }
    }

    #[test]
    fn the_note_round_trips_through_the_label_and_holds_only_while_nothing_reports() {
        let mut shell = term("t1");
        assert_eq!(Hibernation::of(&shell), None);
        shell.labels.insert(LABEL.into(), note().encode());
        assert_eq!(Hibernation::of(&shell), Some(note()));
        assert_eq!(
            Hibernation::of(&shell).unwrap().line(),
            "claude --resume abc-123"
        );

        // An agent started by hand in the pane takes the row back.
        let mut running = agent("t1", "working");
        running.labels.insert(LABEL.into(), note().encode());
        assert_eq!(Hibernation::of(&running), None);
        assert_eq!(Hibernation::noted(&running), Some(note()));

        let mut finished = shell.clone();
        finished.state = "finished".into();
        assert_eq!(Hibernation::of(&finished), None);
    }

    #[test]
    fn a_label_that_is_not_a_note_is_ignored() {
        let mut shell = term("t1");
        for bad in [
            "",
            "yes",
            "{}",
            r#"{"agent":"claude","argv":[]}"#,
            r#"{"agent":"x","argv":[""]}"#,
        ] {
            shell.labels.insert(LABEL.into(), bad.into());
            assert_eq!(Hibernation::of(&shell), None, "{bad}");
        }
    }

    #[test]
    fn the_agent_is_read_from_the_report_then_the_foreground_program() {
        let mut t = agent("t1", "idle");
        t.status.as_mut().unwrap().app = "claude-code".into();
        assert_eq!(agent_of(&t), Some("claude"));

        let mut t = term("t2");
        t.foreground = Some(Foreground {
            pid: 9,
            name: "codex".into(),
            argv: vec!["/opt/bin/codex".into()],
            cwd: "/x".into(),
        });
        assert_eq!(agent_of(&t), Some("codex"));

        let mut t = term("t3");
        t.foreground = Some(Foreground {
            pid: 9,
            name: "vim".into(),
            argv: vec!["vim".into()],
            cwd: "/x".into(),
        });
        assert_eq!(agent_of(&t), None);
    }

    #[test]
    fn resume_commands_follow_each_agents_own_flag() {
        let argv = |agent| resume_argv(agent, "id-1").unwrap().join(" ");
        assert_eq!(argv("claude"), "claude --resume id-1");
        assert_eq!(argv("codex"), "codex resume id-1");
        assert_eq!(argv("copilot"), "copilot --resume=id-1");
        assert_eq!(argv("opencode"), "opencode --session id-1");
        assert_eq!(argv("cursor"), "cursor-agent --resume id-1");
        assert_eq!(resume_argv("vim", "id-1"), None);
    }

    #[test]
    fn a_session_that_is_not_a_plain_token_is_never_typed() {
        for bad in ["", "-rf", "a b", "a;b", "$(x)", "a'b", "a\nb"] {
            assert_eq!(resume_argv("claude", bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_claude_session_is_read_only_from_the_processes_own_file() {
        let text = r#"{"pid":4242,"sessionId":"11111111-2222-4333-8444-555555555555","cwd":"/x","status":"idle"}"#;
        assert_eq!(
            claude_session(text, 4242).as_deref(),
            Some("11111111-2222-4333-8444-555555555555")
        );
        assert_eq!(claude_session(text, 1), None);
        assert_eq!(claude_session("not json", 4242), None);
        assert_eq!(claude_session(r#"{"pid":4242}"#, 4242), None);
        assert_eq!(
            claude_session(r#"{"pid":4242,"sessionId":"a b"}"#, 4242),
            None
        );
    }

    #[test]
    fn the_codex_session_is_the_earliest_rollout_the_process_holds_open() {
        let listing = "\
lrwx------ 1 u u 64 Dec  4 15:00 0 -> /dev/pts/3
l-wx------ 1 u u 64 Dec  4 15:00 21 -> /h/sessions/2026/12/04/rollout-2026-12-04T14-09-46-0199aaaa-0000-7000-8000-000000000007.jsonl
l-wx------ 1 u u 64 Dec  4 15:00 19 -> /h/sessions/2026/12/04/rollout-2026-12-04T13-37-35-0199aaaa-0000-7000-8000-000000000001_0199aaaa-0000-7000-8000-000000000008.jsonl
l-wx------ 1 u u 64 Dec  4 15:00 23 -> /h/sessions/2026/12/04/rollout-2026-12-04T15-22-56-0199aaaa-0000-7000-8000-000000000006.jsonl
";
        assert_eq!(
            codex_session(listing).as_deref(),
            Some("0199aaaa-0000-7000-8000-000000000001")
        );
        // `lsof -Fn` prefixes each name with `n`.
        let lsof = "p77\nn/h/sessions/rollout-2026-12-04T13-37-35-0199aaaa-0000-7000-8000-000000000001.jsonl\n";
        assert_eq!(
            codex_session(lsof).as_deref(),
            Some("0199aaaa-0000-7000-8000-000000000001")
        );
        // A resumed session's file is newer than its helpers' but names the session.
        let resumed = "\
/h/rollout-2026-12-09T12-27-29-0199aaaa-0000-7000-8000-000000000005.jsonl
/h/rollout-2026-12-10T09-56-36-0199aaaa-0000-7000-8000-000000000002_0199aaaa-0000-7000-8000-000000000003.jsonl
/h/rollout-2026-12-09T19-17-33-0199aaaa-0000-7000-8000-000000000004.jsonl
";
        assert_eq!(
            codex_session(resumed).as_deref(),
            Some("0199aaaa-0000-7000-8000-000000000002")
        );
        assert_eq!(
            codex_session(
                "rollout-2026-12-10T09-56-36-0199aaaa-0000-7000-8000-000000000002_junk.jsonl"
            ),
            None
        );
        assert_eq!(codex_session("nothing open\n"), None);
        assert_eq!(
            codex_session("rollout-2026-12-04T13-37-35-not-a-uuid.jsonl"),
            None
        );
    }

    #[test]
    fn a_resume_line_quotes_only_what_a_shell_would_split() {
        let line =
            |args: &[&str]| shell_line(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert_eq!(
            line(&["claude", "--resume", "abc-1"]),
            "claude --resume abc-1"
        );
        assert_eq!(line(&["copilot", "--resume=abc"]), "copilot --resume=abc");
        assert_eq!(line(&["a b", "it's", ""]), "'a b' 'it'\\''s' ''");
    }
}
