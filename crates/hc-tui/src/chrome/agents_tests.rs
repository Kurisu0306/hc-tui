//! Space headers, folds, the chip filter and state ages in the grouped
//! agents panel.

use crate::chrome::agent_filter::AgentPanelFilter;
use crate::chrome::agent_folds::AgentFolds;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellSnapshot};
use crate::config::AgentPanelSortConfig::{self, Priority, Spaces};
use crate::project::project;
use crate::sidebar::fixture::{agent, view};
use ratatui::{buffer::Buffer, layout::Rect};
use std::collections::HashSet;

const LOCAL: ClientEndpointId = ClientEndpointId::Local;

/// The panel's entries: `▾[space]` or `▸[space]` for a header, the pane id
/// for an agent.
fn entries(
    snapshot: &ClientShellSnapshot,
    shell: &crate::chrome::ClientShellConfig,
    folds: AgentFolds<'_>,
) -> Vec<String> {
    super::super::agent_rows::panel_rows_with_folds(snapshot, shell, &folds)
        .into_iter()
        .map(|row| match row {
            super::PanelRow::Space(header) => format!(
                "{}[{}]",
                if header.collapsed { "▸" } else { "▾" },
                header.label
            ),
            super::PanelRow::Agent(agent) => agent.pane_id,
            super::PanelRow::HelperSummary { hidden_count, .. } => {
                format!("+helpers:{hidden_count}")
            }
            super::PanelRow::PinnedHeader { count, .. } => format!("[pinned {count}]"),
            super::PanelRow::IdleHeader { count, .. } => format!("[idle {count}]"),
        })
        .collect()
}

fn panel(snapshot: &ClientShellSnapshot, sort: AgentPanelSortConfig, headers: bool) -> Vec<String> {
    entries(snapshot, &shell_for(sort, headers), AgentFolds::empty())
}

/// The panel with the spaces named `folded` folded.
fn folded_rows(
    snapshot: &ClientShellSnapshot,
    shell: &crate::chrome::ClientShellConfig,
    folded: &[&str],
) -> Vec<String> {
    let local = folded.iter().map(|name| (*name).to_owned()).collect();
    let folds = AgentFolds::from_local(&local);
    entries(snapshot, shell, folds)
}

/// The panel narrowed to the local space named `space`.
fn filtered_rows(
    snapshot: &ClientShellSnapshot,
    shell: &crate::chrome::ClientShellConfig,
    space: &str,
) -> Vec<String> {
    let filter = AgentPanelFilter {
        endpoint_id: LOCAL,
        space: space.into(),
    };
    let folds = AgentFolds {
        filter: Some(&filter),
        ..AgentFolds::empty()
    };
    entries(snapshot, shell, folds)
}

fn spaced(address: &str, word: &str, space: &str, created_ms: u64) -> hc_proto::terminal::Terminal {
    let mut agent = agent(address, word);
    agent.labels.insert("herdr.space".into(), space.into());
    agent.created_ms = created_ms;
    agent
}

fn two_spaces() -> ClientShellSnapshot {
    let terms = vec![
        spaced("t1", "idle", "bambooworks", 0),
        spaced("t2", "working", "bambooworks", 0),
        spaced("t3", "blocked", "dev-workspace", 0),
    ];
    project(&view(terms, vec![]), Some("t1")).snapshot
}

/// Space `S` (`t3`, `t5`) and space `U` (`t9`).
fn s_and_u() -> ClientShellSnapshot {
    let terms = vec![
        spaced("t3", "idle", "S", 0),
        spaced("t5", "idle", "S", 1),
        spaced("t9", "idle", "U", 2),
    ];
    project(&view(terms, vec![]), Some("t3")).snapshot
}

fn shell_for(sort: AgentPanelSortConfig, headers: bool) -> crate::chrome::ClientShellConfig {
    let mut shell = crate::chrome::ClientShellConfig::from_config(
        &crate::config::Config::default(),
        None,
        None,
        std::path::PathBuf::new(),
    );
    shell.agent_panel_sort = sort;
    shell.agent_panel_space_headers = headers;
    shell
}

fn drawn(
    snapshot: &ClientShellSnapshot,
    shell: &crate::chrome::ClientShellConfig,
    folds: AgentFolds<'_>,
    (width, height): (u16, u16),
) -> (Buffer, crate::chrome::render::ShellHitMap, Vec<String>) {
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
    let mut hits = crate::chrome::render::ShellHitMap::default();
    let (mut scroll, mut reveal) = (0, false);
    super::render_agent_panel_with_folds(
        &mut buffer,
        Rect::new(0, 0, width, height),
        snapshot,
        shell,
        &folds,
        &mut scroll,
        &mut reveal,
        None,
        &mut hits,
    );
    let lines = (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    (buffer, hits, lines)
}

#[test]
fn space_headers_head_each_space_of_the_grouped_agents_panel() {
    assert_eq!(
        panel(&two_spaces(), Spaces, true),
        ["▾[bambooworks]", "t1", "t2", "▾[dev-workspace]", "t3"]
    );
}

#[test]
fn the_grouped_agents_panel_has_headers_unless_switched_off() {
    let ui = crate::config::UiConfig::default();
    assert!(ui.agent_panel_space_headers);
    assert_eq!(ui.agent_panel_sort, Spaces);
    assert_eq!(panel(&two_spaces(), Spaces, false), ["t1", "t2", "t3"]);
}

#[test]
fn priority_agents_panel_stays_flat_with_space_headers_on() {
    assert_eq!(panel(&two_spaces(), Priority, true), ["t3", "t2", "t1"]);
}

#[test]
fn agents_of_one_space_get_no_header() {
    let terms = vec![spaced("t1", "idle", "S", 0), spaced("t2", "idle", "S", 1)];
    let snapshot = project(&view(terms, vec![]), Some("t1")).snapshot;
    assert_eq!(panel(&snapshot, Spaces, true), ["t1", "t2"]);
    // A saved fold cannot hide agents under a header nobody can click.
    assert_eq!(
        folded_rows(&snapshot, &shell_for(Spaces, true), &["S"]),
        ["t1", "t2"]
    );
    assert_eq!(
        super::ordered_agent_pane_ids_in(
            &snapshot,
            super::AgentListOrder {
                sort: Spaces,
                space: None,
                collapsed: Some(&HashSet::from(["S".to_owned()])),
                tree: false,
            },
        ),
        ["t1", "t2"]
    );
}

#[test]
fn a_folded_space_keeps_its_header_and_loses_its_agents() {
    let snapshot = s_and_u();
    let shell = shell_for(Spaces, true);
    assert_eq!(
        folded_rows(&snapshot, &shell, &[]),
        ["▾[S]", "t3", "t5", "▾[U]", "t9"]
    );
    assert_eq!(
        folded_rows(&snapshot, &shell, &["S"]),
        ["▸[S]", "▾[U]", "t9"]
    );
    assert_eq!(
        folded_rows(&snapshot, &shell, &["S", "U"]),
        ["▸[S]", "▸[U]"]
    );
    // Without headers, or by priority, there is nothing to click: the fold
    // set is ignored.
    for (sort, headers) in [(Priority, true), (Spaces, false)] {
        let flat = shell_for(sort, headers);
        let mut rows = folded_rows(&snapshot, &flat, &["S"]);
        rows.sort();
        assert_eq!(rows, ["t3", "t5", "t9"], "{sort:?} {headers}");
    }
}

#[test]
fn folded_agents_leave_the_order_navigation_steps_through() {
    let snapshot = s_and_u();
    let shell = shell_for(Spaces, true);
    let local = HashSet::from(["S".to_owned()]);
    let folds = AgentFolds::from_local(&local);
    let order = |shell: &crate::chrome::ClientShellConfig| {
        super::ordered_agent_pane_ids_in(
            &snapshot,
            shell.agent_list_order(folds, &LOCAL, &snapshot),
        )
    };
    assert_eq!(order(&shell), ["t9"]);
    // A panel that draws no headers has no folds.
    assert_eq!(order(&shell_for(Spaces, false)), ["t3", "t5", "t9"]);
    assert_eq!(order(&shell_for(Priority, true)).len(), 3);
}

#[test]
fn a_chip_filter_keeps_one_space_and_draws_no_headers() {
    let snapshot = s_and_u();
    let shell = shell_for(Spaces, true);
    assert_eq!(filtered_rows(&snapshot, &shell, "S"), ["t3", "t5"]);
    assert_eq!(filtered_rows(&snapshot, &shell, "U"), ["t9"]);
    // A filter naming a space that has since closed is inert.
    assert_eq!(
        filtered_rows(&snapshot, &shell, "gone"),
        ["▾[S]", "t3", "t5", "▾[U]", "t9"]
    );
    // By priority the filter still narrows the list.
    assert_eq!(
        filtered_rows(&snapshot, &shell_for(Priority, true), "S").len(),
        2
    );
}

#[test]
fn a_header_names_its_space_and_folds_from_the_control_at_its_right_edge() {
    let snapshot = s_and_u();
    let shell = shell_for(Spaces, true);
    let local = HashSet::from(["S".to_owned()]);
    let folds = AgentFolds::from_local(&local);
    let (buffer, hits, lines) = drawn(&snapshot, &shell, folds, (30, 14));
    let s_line = lines.iter().position(|l| l.starts_with(" S")).expect("S");
    let u_line = lines.iter().position(|l| l.starts_with(" U")).expect("U");
    assert!(lines[s_line].ends_with("2 ▸"), "{:?}", lines[s_line]);
    assert!(lines[u_line].ends_with('▾'), "{:?}", lines[u_line]);
    assert_eq!(u_line, s_line + 1, "folded spaces stack");
    assert!(!lines.iter().any(|l| l.contains("t3")));
    let toggles = hits
        .extra
        .agent_space_headers
        .iter()
        .map(|(rect, space)| (rect.x, rect.y as usize, rect.width, space.as_str()))
        .collect::<Vec<_>>();
    // The control and one cell of margin before it; the rest only names the space.
    assert_eq!(toggles, [(26, s_line, 4, "S"), (28, u_line, 2, "U")]);
    let label = &buffer[(1, s_line as u16)];
    assert_eq!(label.fg, shell.palette.overlay0);
    assert!(label.modifier.contains(ratatui::style::Modifier::BOLD));
    assert_eq!(buffer[(29, s_line as u16)].fg, shell.palette.accent);
}

#[test]
fn a_header_keeps_a_blank_line_from_the_rows_above_and_none_from_its_own() {
    let (_, _, lines) = drawn(
        &s_and_u(),
        &shell_for(Spaces, true),
        AgentFolds::empty(),
        (30, 20),
    );
    let s_line = lines.iter().position(|l| l.starts_with(" S")).expect("S");
    let u_line = lines.iter().position(|l| l.starts_with(" U")).expect("U");
    assert!(!lines[s_line + 1].is_empty(), "t3 sits right under S");
    assert!(lines[u_line - 1].is_empty(), "a blank line above U");
    assert!(!lines[u_line - 2].is_empty());
    assert!(!lines[u_line + 1].is_empty(), "t9 sits right under U");
}

#[test]
fn a_header_on_the_last_line_leaves_the_sidebars_fold_control_free() {
    let snapshot = s_and_u();
    let local = HashSet::from(["S".to_owned(), "U".to_owned()]);
    // Title, chips, a blank line and the two folded headers.
    let shell = shell_for(Spaces, true);
    let (_, hits, lines) = drawn(&snapshot, &shell, AgentFolds::from_local(&local), (30, 6));
    assert!(lines[4].ends_with("2 ▸"), "{lines:?}");
    assert_eq!(lines[5].chars().count(), 28, "{lines:?}");
    assert!(lines[5].ends_with("1 ▸"), "{lines:?}");
    let (last, _) = hits.extra.agent_space_headers.last().unwrap();
    assert_eq!((last.y, last.right()), (5, 28));
}

#[test]
fn chips_offer_each_space_with_agents_and_mark_the_chosen_one() {
    let snapshot = s_and_u();
    let shell = shell_for(Spaces, true);
    let (_, hits, lines) = drawn(&snapshot, &shell, AgentFolds::empty(), (30, 14));
    assert_eq!(lines[2], "  all  S  U");
    let targets = hits
        .extra
        .agent_filter_chips
        .iter()
        .map(|(_, target)| target.as_ref().map(|filter| filter.space.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(targets, [None, Some("S"), Some("U")]);

    let filter = AgentPanelFilter {
        endpoint_id: LOCAL,
        space: "U".into(),
    };
    let folds = AgentFolds {
        filter: Some(&filter),
        ..AgentFolds::empty()
    };
    let (buffer, hits, _) = drawn(&snapshot, &shell, folds, (30, 14));
    let (chosen, _) = hits.extra.agent_filter_chips[2];
    assert_eq!(buffer[(chosen.x + 1, chosen.y)].fg, shell.palette.accent);
    assert_eq!(hits.agents.len(), 1, "only U's agent is listed");
}

#[test]
fn one_space_offers_no_chips_and_no_mouse_offers_none() {
    let terms = vec![spaced("t1", "idle", "S", 0), spaced("t2", "idle", "S", 1)];
    let snapshot = project(&view(terms, vec![]), Some("t1")).snapshot;
    let shell = shell_for(Spaces, true);
    let (_, hits, lines) = drawn(&snapshot, &shell, AgentFolds::empty(), (30, 14));
    assert!(hits.extra.agent_filter_chips.is_empty());
    assert!(lines[2].is_empty(), "the spacer row under the title");
    assert!(!lines[3].is_empty(), "the list starts where it always did");

    let mut keyboard = shell_for(Spaces, true);
    keyboard.mouse_capture = false;
    let (_, hits, _) = drawn(&s_and_u(), &keyboard, AgentFolds::empty(), (30, 14));
    assert!(hits.extra.agent_filter_chips.is_empty());
    assert!(hits.extra.agent_space_headers.is_empty());
}

#[test]
fn a_row_shows_its_state_age_only_where_the_text_keeps_room() {
    let mut term = spaced("t1", "working", "S", 0);
    term.status_ms = Some(1_000);
    term.title = "fix the login bug".into();
    let snapshot = project(&view(vec![term], vec![]), Some("t1")).snapshot;
    let shell = shell_for(Spaces, true);
    let row =
        super::super::agent_rows::agent_row_at(&snapshot, "t1", &shell, None, 1_000 + 5 * 60_000)
            .expect("row");
    assert_eq!(row.age.as_deref(), Some("5m"));

    let draw = |width: u16| {
        let mut buffer = Buffer::empty(Rect::new(0, 0, width, 2));
        let shown = super::render_agent_row(&mut buffer, Rect::new(0, 0, width, 2), &row, &shell);
        let line = (0..width)
            .map(|x| buffer[(x, 0)].symbol())
            .collect::<String>();
        (shown, line)
    };
    let (shown, line) = draw(20);
    assert!(shown);
    assert!(line.ends_with(" 5m"), "{line:?}");
    assert!(
        line.contains('…'),
        "the title gives way to the age: {line:?}"
    );
    // 1 indent + 3 for the age + 8 of text is the least that shows an age.
    assert!(draw(12).0);
    let (shown, line) = draw(11);
    assert!(!shown);
    assert!(!line.contains("5m"), "{line:?}");
}

#[test]
fn an_agent_that_never_reported_has_no_age() {
    let snapshot = two_spaces();
    let shell = shell_for(Spaces, true);
    let row = super::agent_row(&snapshot, "t1", &shell, None).expect("row");
    assert_eq!(row.age, None);
}

#[test]
fn rows_that_only_name_the_space_go_under_a_header_or_filter() {
    use crate::config::AgentSidebarToken as T;
    let mut shell = shell_for(Spaces, true);
    shell.agents.rows = vec![vec![T::StateIcon, T::Agent], vec![T::Workspace]];
    let lines_of = |snapshot: &ClientShellSnapshot, folds: AgentFolds<'_>| {
        super::super::agent_rows::panel_rows_with_folds(snapshot, &shell, &folds)
            .into_iter()
            .filter_map(|row| match row {
                super::PanelRow::Agent(row) => Some(row.rows.len()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(lines_of(&s_and_u(), AgentFolds::empty()), [1, 1, 1]);
    // One space draws no header, so its rows keep naming it.
    let terms = vec![spaced("t1", "idle", "S", 0)];
    let lone = project(&view(terms, vec![]), Some("t1")).snapshot;
    assert_eq!(lines_of(&lone, AgentFolds::empty()), [2]);
}

/// An agent stopped with a reason, named and titled as a real one reports.
fn stopped(address: &str, word: &str, msg: &str) -> hc_proto::terminal::Terminal {
    let mut term = spaced(address, word, "S", 0);
    term.title = format!("title {address}");
    let status = term.status.as_mut().expect("reported");
    status.app = "codex".into();
    status.msg = msg.into();
    term
}

#[test]
fn a_stopped_agent_says_so_and_why_under_its_title() {
    let terms = vec![
        stopped("t1", "blocked", "Run cargo test?"),
        stopped("t2", "error", "rate limited"),
        stopped("t3", "working", "reading"),
    ];
    let snapshot = project(&view(terms, vec![]), None).snapshot;
    let shell = shell_for(Spaces, true);
    let (buffer, _, lines) = drawn(&snapshot, &shell, AgentFolds::empty(), (30, 14));
    assert_eq!(
        lines[3..11],
        [
            " × title t1",
            "   codex · blocked",
            "   Run cargo test?",
            " ! title t2",
            "   codex · error",
            "   rate limited",
            " ◐ title t3",
            "   codex",
        ]
    );
    let palette = &shell.palette;
    assert_eq!(buffer[(1, 6)].fg, palette.red);
    assert_eq!(buffer[(11, 7)].fg, palette.red);
    // Read in this order: the title, the reason, and the rest quieter.
    assert_eq!(buffer[(3, 3)].fg, palette.subtext0);
    assert_eq!(buffer[(3, 5)].fg, palette.text);
    assert_eq!(buffer[(3, 4)].fg, palette.overlay0);
}

#[test]
fn a_space_with_a_failed_agent_keeps_its_chip_noticeable() {
    let terms = vec![spaced("t1", "error", "S", 0), spaced("t2", "idle", "U", 1)];
    let snapshot = project(&view(terms, vec![]), None).snapshot;
    let shell = shell_for(Spaces, true);
    let (buffer, hits, _) = drawn(&snapshot, &shell, AgentFolds::empty(), (30, 14));
    let (chip, _) = hits.extra.agent_filter_chips[1];
    assert_eq!(buffer[(chip.x + 1, chip.y)].fg, shell.palette.red);
}

#[test]
fn a_long_agents_list_counts_what_is_out_of_view() {
    let words = ["error", "idle", "idle", "idle", "idle", "blocked"];
    let terms = words
        .iter()
        .enumerate()
        .map(|(index, word)| spaced(&format!("t{index}"), word, "S", index as u64))
        .collect();
    let snapshot = project(&view(terms, vec![]), None).snapshot;
    let mut shell = shell_for(Spaces, true);
    shell.agents.rows = vec![vec![crate::config::AgentSidebarToken::StateIcon]];
    let hint = |height: u16, mut scroll: usize| {
        let area = Rect::new(0, 0, 30, height);
        let mut buffer = Buffer::empty(area);
        let mut hits = crate::chrome::render::ShellHitMap::default();
        super::render_agent_panel(
            &mut buffer,
            area,
            &snapshot,
            &shell,
            &HashSet::new(),
            &mut scroll,
            &mut false,
            &mut hits,
        );
        let line = (0..30)
            .map(|x| buffer[(x, height - 1)].symbol())
            .collect::<String>();
        (line.trim_end().to_owned(), hits.agents.len())
    };
    // Three lines of title, five for the list: four agents and the hint.
    assert_eq!(hint(8, 0), (" ↓ 2 more ×".into(), 4));
    assert_eq!(hint(8, 1), (" ↑ 1 !  ↓ 1 ×".into(), 4));
    assert_eq!(hint(8, 9), (" ↑ 2 more !".into(), 4));
    // A list that fits has no hint, and a very short one keeps its lines for agents.
    assert_eq!(hint(9, 0), (" ×".into(), 6));
    assert_eq!(hint(7, 0).1, 4);
}

/// A hibernated pane: a live shell carrying the note, reporting nothing.
fn asleep(
    address: &str,
    space: &str,
    created_ms: u64,
    title: &str,
) -> hc_proto::terminal::Terminal {
    let mut term = spaced(address, "idle", space, created_ms);
    term.status = None;
    term.labels.insert(
        crate::hibernate::LABEL.into(),
        crate::hibernate::Hibernation {
            agent: "codex".into(),
            argv: vec!["codex".into(), "resume".into(), "abc".into()],
            title: Some(title.into()),
            since_ms: 1_700_000_000_000,
        }
        .encode(),
    );
    term
}

#[test]
fn a_hibernated_pane_keeps_a_row_with_its_session_title_after_its_spaces_running_agents() {
    let terms = vec![
        asleep("t1", "S", 0, "fix the parser"),
        spaced("t2", "idle", "S", 1),
        asleep("t3", "U", 0, "write the docs"),
        spaced("t4", "working", "U", 1),
    ];
    let snapshot = project(&view(terms, vec![]), Some("t2")).snapshot;
    let row = snapshot.agents.iter().find(|a| a.pane_id == "t1").unwrap();
    use crate::chrome::status::AgentStatus;
    assert_eq!(row.agent_status, AgentStatus::Hibernated);
    assert_eq!(row.agent.as_deref(), Some("codex"));
    assert_eq!(row.terminal_title.as_deref(), Some("fix the parser"));
    assert_eq!(row.status_ms, Some(1_700_000_000_000));
    // Spaces keep their order; inside each, the sleeping agent goes last.
    assert_eq!(panel(&snapshot, Spaces, false), ["t2", "t1", "t4", "t3"]);
    // By priority, every running agent comes before every sleeping one.
    let by_priority = panel(&snapshot, Priority, false);
    assert_eq!(by_priority[..2], ["t4", "t2"]);
    assert_eq!(
        by_priority[2..].iter().collect::<HashSet<_>>(),
        HashSet::from([&"t1".to_owned(), &"t3".to_owned()])
    );
    // A sleeping agent never makes its tab or space ask for attention.
    assert_eq!(
        crate::chrome::status::status_priority(AgentStatus::Hibernated),
        0
    );
}
