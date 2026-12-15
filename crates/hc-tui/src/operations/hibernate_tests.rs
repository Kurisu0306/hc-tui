use super::tests::{hello, next, request, store};
use super::*;
use crate::testcore;
use serde_json::{Value, json};

const METHODS: &[&str] = &[
    "terminal.get",
    "terminal.label",
    "terminal.send",
    "machine.exec",
    "file.read",
];

fn exec(stdout: &str, code: i32) -> Value {
    json!({
        "code": code, "signal": null,
        "stdout": crate::selection::base64_encode(stdout.as_bytes()),
        "stderr": "", "truncated": false, "timed_out": false, "ms": 1,
    })
}

/// A shell terminal (pid 100) with Claude Code (pid 4242) in front.
fn claude_pane() -> Value {
    let mut terminal = testcore::minimal_terminal();
    terminal["address"] = json!("t7");
    terminal["pid"] = json!(100);
    terminal["title"] = json!("fix the parser");
    terminal["reported"] = json!(true);
    terminal["status"] = json!({"state": "idle", "app": "claude-code"});
    terminal["foreground"] =
        json!({"pid": 4242, "name": "claude", "argv": ["claude"], "cwd": "/home/user"});
    terminal
}

/// The same pane once the agent is gone: the shell is in front.
fn shell_pane(note: Option<&str>) -> Value {
    let mut terminal = claude_pane();
    terminal["status"] = Value::Null;
    terminal["foreground"] =
        json!({"pid": 100, "name": "zsh", "argv": ["zsh"], "cwd": "/home/user"});
    if let Some(note) = note {
        terminal["labels"] = json!({"herdr.hibernated": note});
    }
    terminal
}

fn hibernate(force: bool) -> Request {
    request(Action::Hibernate {
        terminal: "t7".into(),
        created_ms: 1700000000000,
        force,
    })
}

#[tokio::test]
async fn hibernating_notes_the_session_then_stops_the_agent_and_keeps_the_shell() {
    let (mut store, mut core) = store();
    let server = tokio::spawn(async move {
        hello(&mut core, METHODS).await;
        let get = next(&mut core, "terminal.get").await;
        core.reply(&get["id"], claude_pane()).await;
        let home = next(&mut core, "machine.exec").await;
        assert_eq!(home["params"]["argv"][2], "printf %s \"$HOME\"");
        core.reply(&home["id"], exec("/home/user", 0)).await;
        let read = next(&mut core, "file.read").await;
        assert_eq!(
            read["params"]["path"],
            "/home/user/.claude/sessions/4242.json"
        );
        core.reply(
            &read["id"],
            json!({"text": r#"{"pid":4242,"sessionId":"11111111-2222-4333-8444-555555555555","status":"idle"}"#}),
        )
        .await;
        // The note is written before anything is stopped.
        let label = next(&mut core, "terminal.label").await;
        let note: Value = serde_json::from_str(
            label["params"]["labels"]["herdr.hibernated"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(note["agent"], "claude");
        assert_eq!(
            note["argv"],
            json!(["claude", "--resume", "11111111-2222-4333-8444-555555555555"])
        );
        assert_eq!(note["title"], "fix the parser");
        core.reply(&label["id"], json!({})).await;
        let kill = next(&mut core, "machine.exec").await;
        assert_eq!(
            kill["params"]["argv"][2], "kill -TERM 4242",
            "the agent, never the shell"
        );
        core.reply(&kill["id"], exec("", 0)).await;
        let get = next(&mut core, "terminal.get").await;
        core.reply(&get["id"], shell_pane(None)).await;
    });
    store.submit(hibernate(false)).unwrap();
    assert!(matches!(
        store.results.recv().await.unwrap(),
        Ok(Outcome::Done)
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn a_working_agent_is_not_hibernated_unless_forced() {
    let (mut store, mut core) = store();
    let server = tokio::spawn(async move {
        hello(&mut core, METHODS).await;
        let get = next(&mut core, "terminal.get").await;
        let mut busy = claude_pane();
        busy["status"]["state"] = json!("working");
        core.reply(&get["id"], busy).await;
    });
    store.submit(hibernate(false)).unwrap();
    let error = store.results.recv().await.unwrap().err().unwrap();
    assert!(error.contains("working or waiting"), "{error}");
    server.await.unwrap();
}

#[tokio::test]
async fn an_agent_that_is_the_terminals_own_program_or_unknown_is_refused() {
    for (pane, expected) in [
        (
            {
                let mut own = claude_pane();
                own["pid"] = json!(4242);
                own
            },
            "own program",
        ),
        (
            {
                let mut vim = shell_pane(None);
                vim["foreground"] = json!({"pid": 9, "name": "vim", "argv": ["vim"], "cwd": "/"});
                vim
            },
            "no agent hc-tui can resume",
        ),
    ] {
        let (mut store, mut core) = store();
        let server = tokio::spawn(async move {
            hello(&mut core, METHODS).await;
            let get = next(&mut core, "terminal.get").await;
            core.reply(&get["id"], pane).await;
        });
        store.submit(hibernate(true)).unwrap();
        let error = store.results.recv().await.unwrap().err().unwrap();
        assert!(error.contains(expected), "{error}");
        server.await.unwrap();
    }
}

#[tokio::test]
async fn a_session_that_cannot_be_read_leaves_the_agent_running() {
    let (mut store, mut core) = store();
    let server = tokio::spawn(async move {
        hello(&mut core, METHODS).await;
        let get = next(&mut core, "terminal.get").await;
        core.reply(&get["id"], claude_pane()).await;
        let home = next(&mut core, "machine.exec").await;
        core.reply(&home["id"], exec("/home/user", 0)).await;
        let read = next(&mut core, "file.read").await;
        core.reply(&read["id"], json!({"text": "{}"})).await;
        // Nothing else is asked: no label, no kill.
    });
    store.submit(hibernate(false)).unwrap();
    let error = store.results.recv().await.unwrap().err().unwrap();
    assert!(error.contains("could not be read"), "{error}");
    server.await.unwrap();
}

#[tokio::test]
async fn waking_types_the_resume_command_and_clears_the_note() {
    let note = r#"{"agent":"claude","argv":["claude","--resume","abc-1"],"since_ms":5}"#;
    let (mut store, mut core) = store();
    let server = tokio::spawn(async move {
        hello(&mut core, METHODS).await;
        let get = next(&mut core, "terminal.get").await;
        core.reply(&get["id"], shell_pane(Some(note))).await;
        let send = next(&mut core, "terminal.send").await;
        assert_eq!(send["params"]["terminal"], "t7");
        assert_eq!(send["params"]["text"], "claude --resume abc-1");
        core.reply(&send["id"], json!({})).await;
        let label = next(&mut core, "terminal.label").await;
        assert_eq!(label["params"]["labels"]["herdr.hibernated"], "");
        core.reply(&label["id"], json!({})).await;
    });
    store
        .submit(request(Action::Wake {
            terminal: "t7".into(),
            created_ms: 1700000000000,
        }))
        .unwrap();
    assert!(matches!(
        store.results.recv().await.unwrap(),
        Ok(Outcome::Done)
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn waking_waits_for_a_free_shell() {
    let note = r#"{"agent":"claude","argv":["claude","--resume","abc-1"]}"#;
    let (mut store, mut core) = store();
    let server = tokio::spawn(async move {
        hello(&mut core, METHODS).await;
        let get = next(&mut core, "terminal.get").await;
        let mut busy = shell_pane(Some(note));
        busy["foreground"] = json!({"pid": 9, "name": "vim", "argv": ["vim"], "cwd": "/"});
        core.reply(&get["id"], busy).await;
    });
    store
        .submit(request(Action::Wake {
            terminal: "t7".into(),
            created_ms: 1700000000000,
        }))
        .unwrap();
    let error = store.results.recv().await.unwrap().err().unwrap();
    assert!(error.contains("A program is running"), "{error}");
    server.await.unwrap();
}

#[tokio::test]
async fn an_antigravity_pane_hibernates_with_the_flags_it_was_started_with() {
    let (mut store, mut core) = store();
    let server = tokio::spawn(async move {
        hello(&mut core, METHODS).await;
        let mut pane = claude_pane();
        pane["status"] = json!({"state": "idle", "app": "antigravity"});
        pane["foreground"] = json!({
            "pid": 4242, "name": "agy", "cwd": "/home/user",
            "argv": ["/home/user/.local/bin/agy", "--model", "provider/model", "--dangerously-skip-permissions"],
        });
        let get = next(&mut core, "terminal.get").await;
        core.reply(&get["id"], pane).await;
        let files = next(&mut core, "machine.exec").await;
        assert!(
            files["params"]["argv"][2]
                .as_str()
                .unwrap()
                .contains("/proc/4242/fd")
        );
        core.reply(
            &files["id"],
            exec(
                "lrwx------ 1 u u 64 Dec 14 19:23 11 -> /home/user/.gemini/antigravity-cli/presence/11111111-2222-4333-8444-555555555555.lock\n",
                0,
            ),
        )
        .await;
        let label = next(&mut core, "terminal.label").await;
        let note: Value = serde_json::from_str(
            label["params"]["labels"]["herdr.hibernated"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(note["agent"], "agy");
        assert_eq!(
            note["argv"],
            json!([
                "agy",
                "--model",
                "provider/model",
                "--dangerously-skip-permissions",
                "--conversation",
                "11111111-2222-4333-8444-555555555555"
            ])
        );
        core.reply(&label["id"], json!({})).await;
        let kill = next(&mut core, "machine.exec").await;
        assert_eq!(kill["params"]["argv"][2], "kill -TERM 4242");
        core.reply(&kill["id"], exec("", 0)).await;
        let get = next(&mut core, "terminal.get").await;
        core.reply(&get["id"], shell_pane(None)).await;
    });
    store.submit(hibernate(false)).unwrap();
    assert!(matches!(
        store.results.recv().await.unwrap(),
        Ok(Outcome::Done)
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn waking_answers_the_shells_update_question_before_typing() {
    let note = r#"{"agent":"codex","argv":["codex","resume","abc-1"],"since_ms":5}"#;
    let (mut store, mut core) = store();
    let server = tokio::spawn(async move {
        hello(
            &mut core,
            &[
                "terminal.get",
                "terminal.label",
                "terminal.send",
                "terminal.read",
                "terminal.keys",
            ],
        )
        .await;
        let get = next(&mut core, "terminal.get").await;
        core.reply(&get["id"], shell_pane(Some(note))).await;
        let asking = "[oh-my-zsh] Would you like to update? [Y/n] ";
        let read = next(&mut core, "terminal.read").await;
        assert_eq!(read["params"]["terminal"], "t7");
        core.reply(
            &read["id"],
            json!({"text": asking, "complete": true, "how": "screen"}),
        )
        .await;
        // One key, no Enter: the question takes a single character.
        let keys = next(&mut core, "terminal.keys").await;
        assert_eq!(keys["params"]["keys"], json!(["n"]));
        core.reply(&keys["id"], json!({})).await;
        // Still on screen at the first look, gone at the second.
        let read = next(&mut core, "terminal.read").await;
        core.reply(
            &read["id"],
            json!({"text": asking, "complete": true, "how": "screen"}),
        )
        .await;
        let read = next(&mut core, "terminal.read").await;
        let answered =
            format!("{asking}n\n[oh-my-zsh] You can update manually by running `omz update`\n~ > ");
        core.reply(
            &read["id"],
            json!({"text": answered, "complete": true, "how": "screen"}),
        )
        .await;
        let send = next(&mut core, "terminal.send").await;
        assert_eq!(
            send["params"]["text"], "codex resume abc-1",
            "the whole line, typed at the prompt"
        );
        core.reply(&send["id"], json!({})).await;
        let label = next(&mut core, "terminal.label").await;
        core.reply(&label["id"], json!({})).await;
    });
    store
        .submit(request(Action::Wake {
            terminal: "t7".into(),
            created_ms: 1700000000000,
        }))
        .unwrap();
    assert!(matches!(
        store.results.recv().await.unwrap(),
        Ok(Outcome::Done)
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn a_shell_at_its_prompt_is_typed_into_at_once() {
    let note = r#"{"agent":"codex","argv":["codex","resume","abc-1"],"since_ms":5}"#;
    let (mut store, mut core) = store();
    let server = tokio::spawn(async move {
        hello(
            &mut core,
            &[
                "terminal.get",
                "terminal.label",
                "terminal.send",
                "terminal.read",
                "terminal.keys",
            ],
        )
        .await;
        let get = next(&mut core, "terminal.get").await;
        core.reply(&get["id"], shell_pane(Some(note))).await;
        let read = next(&mut core, "terminal.read").await;
        core.reply(
            &read["id"],
            json!({"text": "~ > \n", "complete": true, "how": "screen"}),
        )
        .await;
        let send = next(&mut core, "terminal.send").await;
        assert_eq!(send["params"]["text"], "codex resume abc-1");
        core.reply(&send["id"], json!({})).await;
        let label = next(&mut core, "terminal.label").await;
        core.reply(&label["id"], json!({})).await;
    });
    store
        .submit(request(Action::Wake {
            terminal: "t7".into(),
            created_ms: 1700000000000,
        }))
        .unwrap();
    assert!(matches!(
        store.results.recv().await.unwrap(),
        Ok(Outcome::Done)
    ));
    server.await.unwrap();
}
