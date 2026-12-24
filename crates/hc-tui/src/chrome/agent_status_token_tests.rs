//! hc-tui only: the `status_message` token of `[sidebar.agents]` rows shows
//! the agent's reported status message, placed and styled like the other
//! tokens. Where a row has no such token, nothing changes.

use ratatui::style::{Color, Modifier};

use super::agent_rows::agent_row;
use super::agent_tree_fixture::{buffer, lines};
use super::snapshot::ClientShellSnapshot;
use crate::chrome::ClientShellConfig;
use hc_proto::terminal::{Status, Terminal};

/// Claude reporting `working` with `msg` on its root record.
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

/// The lines of the agent row of `t1`, trimmed, `width` wide.
fn drawn(msg: &str, shell: &ClientShellConfig, width: u16) -> Vec<String> {
    let row = agent_row(&snapshot(msg), "t1", shell, None).expect("t1 row");
    lines(&row, shell, width)
        .iter()
        .map(|line| line.trim().to_owned())
        .collect()
}

const MSG: &str = "2 shells still running";

#[test]
fn without_the_token_the_rows_are_unchanged() {
    let disabled = shell("[ui]\nagent_row_status_message = false\n");
    assert_eq!(drawn(MSG, &disabled, 40), drawn("", &disabled, 40));
    let custom = shell("[ui.sidebar.agents]\nrows = [['state_icon', 'agent']]\n");
    assert_eq!(drawn(MSG, &custom, 40), drawn("", &custom, 40));
}

#[test]
fn the_token_goes_where_the_rows_put_it() {
    let after = shell("[ui.sidebar.agents]\nrows = [['agent', 'status_message']]\n");
    assert_eq!(
        drawn(MSG, &after, 40),
        ["claude-code · 2 shells still running"]
    );
    let before = shell("[ui.sidebar.agents]\nrows = [['status_message', 'agent']]\n");
    assert_eq!(
        drawn(MSG, &before, 40),
        ["2 shells still running · claude-code"]
    );
    let own_line =
        shell("[ui.sidebar.agents]\nrows = [['state_icon', 'workspace'], ['status_message']]\n");
    let lines = drawn(MSG, &own_line, 40);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[1], "2 shells still running");
}

#[test]
fn rows_by_agent_can_use_the_token_for_one_agent_only() {
    let text = "[ui.sidebar.agents.rows_by_agent]\nclaude = [['agent', 'status_message']]\n";
    assert_eq!(
        drawn(MSG, &shell(text), 40),
        ["claude-code · 2 shells still running"]
    );
}

#[test]
fn no_message_leaves_no_trace_of_the_token() {
    let after = shell("[ui.sidebar.agents]\nrows = [['agent', 'status_message']]\n");
    for blank in ["", "   ", "\x1b[0m"] {
        assert_eq!(drawn(blank, &after, 40), ["claude-code"], "{blank:?}");
    }
    // A row of nothing else is dropped, not drawn blank.
    let alone = shell("[ui.sidebar.agents]\nrows = [['agent'], ['status_message']]\n");
    assert_eq!(drawn("", &alone, 40), ["claude-code"]);
    assert_eq!(drawn(MSG, &alone, 40).len(), 2);
}

#[test]
fn a_narrow_row_truncates_the_message_on_its_line() {
    let after = shell("[ui.sidebar.agents]\nrows = [['agent', 'status_message']]\n");
    let narrow = drawn(MSG, &after, 24);
    assert_eq!(narrow.len(), 1, "{narrow:?}");
    assert!(narrow[0].contains('…'), "{narrow:?}");
    assert!(narrow[0].chars().count() <= 24, "{narrow:?}");
}

#[test]
fn the_token_takes_a_style_and_rules_like_the_others() {
    let styled = shell(
        "[ui.sidebar.agents]\nrows = [[{ token = 'status_message', fg = '#ff0000', dim = true, \
         rules = [{ contains = 'shells', bold = true }, { contains = 'secret', hide = true }] }]]\n",
    );
    // The first cell of the message: the row's first non-blank cell after
    // its state icon.
    let message_cell = |msg: &str| {
        let row = agent_row(&snapshot(msg), "t1", &styled, None).expect("t1 row");
        let cells = buffer(&row, &styled, 40);
        let text = (0..40).map(|x| cells[(x, 0)].symbol()).collect::<String>();
        let x = text.find(msg.chars().next().unwrap())?;
        Some(cells[(x as u16, 0)].clone())
    };
    let shown = message_cell(MSG).expect("the message shows");
    assert_eq!(shown.fg, Color::Rgb(255, 0, 0));
    assert!(shown.modifier.contains(Modifier::DIM));
    assert!(shown.modifier.contains(Modifier::BOLD));
    let plain = message_cell("Fix the parser").expect("the message shows");
    assert!(!plain.modifier.contains(Modifier::BOLD));
    // A `hide` rule drops the token, as it does for any other.
    assert!(!drawn("a secret", &styled, 40).join(" ").contains("secret"));
}
