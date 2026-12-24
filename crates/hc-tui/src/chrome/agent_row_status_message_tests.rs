//! hc-tui only: `[ui] agent_row_status_message = true` puts the
//! `status_message` token on the default agent rows and ends the compact
//! row with the message. Custom `[ui.sidebar.agents]` rows are the user's.
//! Off, every row draws exactly as before.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::agent_rows::agent_row;
use super::agent_tree_fixture::lines;
use super::sidebar_compact::CompactRenderContext;
use super::sidebar_compact_agent_row::{render_compact_agent_row, snapshot_agent_meta};
use super::snapshot::{ClientEndpointId, ClientShellSnapshot};
use crate::chrome::ClientShellConfig;
use hc_proto::terminal::{Status, Terminal};

const MSG: &str = "2 shells still running";

fn claude(msg: &str) -> Terminal {
    let mut term = crate::sidebar::fixture::agent("t1", "working");
    term.status = Some(Status {
        state: "working".into(),
        app: "claude-code".into(),
        msg: msg.into(),
        ..Status::default()
    });
    term.labels.insert("herdr.space".into(), "acme-shop".into());
    term
}

fn snapshot(msg: &str) -> ClientShellSnapshot {
    crate::project::project(
        &crate::sidebar::fixture::view(vec![claude(msg)], vec![]),
        Some("t1"),
    )
    .snapshot
}

/// The shell config of a user config file with `text`.
fn shell(text: &str) -> ClientShellConfig {
    let config: crate::config::Config = toml::from_str(text).unwrap();
    ClientShellConfig::from_config(&config, None, None, std::path::PathBuf::new())
}

fn panel(msg: &str, shell: &ClientShellConfig, width: u16) -> Vec<String> {
    let row = agent_row(&snapshot(msg), "t1", shell, None).expect("t1 row");
    lines(&row, shell, width)
}

#[test]
fn off_the_rows_are_unchanged() {
    let off = shell("[ui]\nagent_row_status_message = false\n");
    assert_eq!(panel(MSG, &off, 40), panel("", &off, 40));
    assert_eq!(panel(MSG, &off, 40)[1], "   claude-code");
}

#[test]
fn on_the_default_rows_end_with_the_message() {
    let on = shell("[ui]\nagent_row_status_message = true\n");
    let drawn = panel(MSG, &on, 40);
    assert_eq!(drawn.len(), 3, "{drawn:?}");
    assert_eq!(drawn[2], "   2 shells still running");
    // The first line is the default one.
    assert_eq!(
        drawn[0],
        panel(MSG, &shell("[ui]\nagent_row_status_message = false\n"), 40)[0]
    );
    // Narrow: truncated on the same lines, never an extra one.
    let narrow = panel(MSG, &on, 20);
    assert_eq!(narrow.len(), 3, "{narrow:?}");
    assert!(narrow[2].contains('…'), "{narrow:?}");
    assert!(narrow[2].chars().count() <= 20, "{narrow:?}");
    // No message: today's text.
    assert_eq!(panel("", &on, 40)[1], "   claude-code");
}

#[test]
fn a_stopped_agents_message_shows_once() {
    let on = shell("[ui]\nagent_row_status_message = true\n");
    let mut term = claude("Run cargo test?");
    term.status.as_mut().unwrap().state = "blocked".into();
    let snapshot =
        crate::project::project(&crate::sidebar::fixture::view(vec![term], vec![]), None).snapshot;
    let row = agent_row(&snapshot, "t1", &on, None).expect("t1 row");
    let drawn = lines(&row, &on, 40);
    assert_eq!(
        drawn[1..],
        ["   claude-code · blocked", "   Run cargo test?"]
    );
}

#[test]
fn it_is_the_same_as_writing_the_token_into_the_default_rows() {
    let by_flag = shell("[ui]\nagent_row_status_message = true\n");
    let by_hand = shell(
        "[ui.sidebar.agents]\nrows = [['state_icon', 'terminal_title_stripped'], \
         ['agent', { token = 'state_text', rules = [{ equals = 'idle', hide = true }, \
         { equals = 'working', hide = true }, { equals = 'unknown', hide = true }] }], \
         ['state_reason', 'status_message']]\n",
    );
    assert_eq!(by_flag.agents, by_hand.agents);
    assert_eq!(panel(MSG, &by_flag, 40), panel(MSG, &by_hand, 40));
}

#[test]
fn custom_rows_win_and_the_flag_does_not_add_to_them() {
    let flag = "[ui]\nagent_row_status_message = true\n";
    let without = format!("{flag}[ui.sidebar.agents]\nrows = [['state_icon', 'agent']]\n");
    assert_eq!(
        panel(MSG, &shell(&without), 40),
        panel("", &shell(&without), 40)
    );
    // With the token in their rows the message shows, flag or not.
    let rows = "[ui.sidebar.agents]\nrows = [['agent', 'status_message']]\n";
    for text in [rows.to_owned(), format!("{flag}{rows}")] {
        let drawn = panel(MSG, &shell(&text), 40);
        assert_eq!(drawn.len(), 1, "{drawn:?}");
        assert!(
            drawn[0].ends_with("claude-code · 2 shells still running"),
            "{drawn:?}"
        );
    }
    // Per-agent rows are the user's as well.
    let by_agent = format!("{flag}[ui.sidebar.agents.rows_by_agent]\nclaude = [['agent']]\n");
    assert_eq!(panel(MSG, &shell(&by_agent), 40).len(), 1);
    assert!(!panel(MSG, &shell(&by_agent), 40)[0].contains("shells"));
}

/// The compact row of `t1`, `width` wide, as text.
fn compact_line(msg: &str, shell: &ClientShellConfig, width: u16) -> String {
    let snapshot = snapshot(msg);
    let row = agent_row(&snapshot, "t1", shell, None).expect("t1 row");
    let meta = snapshot_agent_meta(&snapshot, "t1").expect("t1 meta");
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, 1));
    render_compact_agent_row(
        &mut buffer,
        Rect::new(0, 0, width, 1),
        &row,
        &ClientEndpointId::Local,
        meta,
        None,
        false,
        shell,
        CompactRenderContext::empty(),
    );
    let text = (0..width)
        .map(|x| buffer[(x, 0)].symbol())
        .collect::<String>();
    text.trim_end().to_owned()
}

#[test]
fn compact_rows_end_with_the_message_only_with_the_flag() {
    let compact_off = "[ui]\ncompact_sidebar = true\nstatus_indicators = 'dots'\nagent_row_status_message = false\n";
    let off = compact_line(MSG, &shell(compact_off), 48);
    assert_eq!(off, " acme-shop                                     ●");
    let compact_on = "[ui]\ncompact_sidebar = true\nstatus_indicators = 'dots'\nagent_row_status_message = true\n";
    let on = compact_line(MSG, &shell(compact_on), 48);
    assert_eq!(on, " acme-shop · 2 shells still running            ●");
    // No message: today's row.
    assert_eq!(compact_line("", &shell(compact_on), 48), off);
}

#[test]
fn compact_rows_ignore_custom_rows_and_their_token() {
    // The compact row is one fixed line: `[ui.sidebar.agents]` rows, and the
    // token in them, do not apply. Only the flag adds the message.
    let rows = "[ui]\ncompact_sidebar = true\nagent_row_status_message = false\n[ui.sidebar.agents]\n\
                rows = [['agent', 'status_message']]\n";
    assert_eq!(
        compact_line(MSG, &shell(rows), 48),
        compact_line("", &shell(rows), 48)
    );
    let flagged = rows.replace(
        "agent_row_status_message = false",
        "agent_row_status_message = true",
    );
    assert!(compact_line(MSG, &shell(&flagged), 48).contains("2 shells still running"));
}
