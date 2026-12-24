//! hc-tui only: an agent's reported status message in the snapshot, one clean
//! line of plain text.

use super::snapshot::ClientShellSnapshot;
use hc_proto::terminal::{Status, Terminal};

/// Claude reporting `word` with `msg` on its root record.
fn claude(word: &str, msg: &str) -> Terminal {
    let mut term = crate::sidebar::fixture::agent("t1", word);
    term.status = Some(Status {
        state: word.into(),
        app: "claude-code".into(),
        msg: msg.into(),
        ..Status::default()
    });
    term.labels.insert("herdr.space".into(), "acme-shop".into());
    term
}

fn snapshot(term: Terminal) -> ClientShellSnapshot {
    crate::project::project(
        &crate::sidebar::fixture::view(vec![term], vec![]),
        Some("t1"),
    )
    .snapshot
}

#[test]
fn the_row_carries_the_shown_records_message_else_the_roots() {
    let msg = |term: Terminal| snapshot(term).agents[0].status_msg.clone();
    assert_eq!(
        msg(claude("working", "2 shells still running")).as_deref(),
        Some("2 shells still running")
    );
    // No message, or only blanks: nothing.
    assert_eq!(msg(claude("working", "")), None);
    assert_eq!(msg(claude("working", "  ")), None);
    // Program text is untrusted: one line, no controls or sequences.
    assert_eq!(
        msg(claude("working", "Fix\x1b[31m the\tparser\nsecond line")).as_deref(),
        Some("Fix the parser")
    );
    // A background record wins the row: its own message first, else the
    // root's.
    let mut term = claude("done", "1 shell still running");
    term.records.insert(
        "task-1".into(),
        Status {
            state: "working".into(),
            app: "claude-code".into(),
            title: "Watch the build".into(),
            ..Status::default()
        },
    );
    assert_eq!(msg(term.clone()).as_deref(), Some("1 shell still running"));
    term.records.get_mut("task-1").unwrap().msg = "Polling CI".into();
    assert_eq!(msg(term.clone()).as_deref(), Some("Polling CI"));
    // A record message that cleans to nothing falls back to the root's.
    term.records.get_mut("task-1").unwrap().msg = "\x1b[0m".into();
    assert_eq!(msg(term).as_deref(), Some("1 shell still running"));
}

#[test]
fn a_message_with_no_visible_character_counts_as_none() {
    let msg = |term: Terminal| snapshot(term).agents[0].status_msg.clone();
    // Only a combining mark: nothing to show, so no row text and no
    // separator.
    assert_eq!(msg(claude("working", "\u{0301}")), None);
    // A record message like that falls back to the root's.
    let mut term = claude("done", "1 shell still running");
    term.records.insert(
        "task-1".into(),
        Status {
            state: "working".into(),
            app: "claude-code".into(),
            msg: "\u{0301}".into(),
            ..Status::default()
        },
    );
    assert_eq!(msg(term).as_deref(), Some("1 shell still running"));
}
