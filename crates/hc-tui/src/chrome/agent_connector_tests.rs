//! The connectors a nested row draws: `├` for a child with a sibling below,
//! `└` for the last one, `│` to carry a branch past a deeper child, on the
//! first line and on the later ones.

use super::{PanelRow, panel_rows};
use crate::chrome::agent_tree_fixture::{NEST, buffer, config, lines, plan_terminals, worker};
use crate::config::AgentPanelSortConfig::Spaces;
use crate::project::project_with_options;
use crate::sidebar::fixture::{agent, view};
use hc_proto::terminal::Terminal;

#[rustfmt::skip]
fn drawn(terms: Vec<Terminal>) -> Vec<(String, Vec<String>)> {
    let snapshot = project_with_options(&view(terms, vec![]), Some("t1"), NEST).snapshot;
    let shell = config(Spaces, true);
    panel_rows(&snapshot, &shell, &Default::default()).into_iter().filter_map(|row| match row {
            PanelRow::Agent(row) => Some((row.pane_id.clone(), lines(&row, &shell, 40))),
            PanelRow::Space { .. }
            | PanelRow::HelperSummary { .. }
            | PanelRow::PinnedHeader { .. }
            | PanelRow::IdleHeader { .. } => None, }).collect()
}

#[rustfmt::skip]
fn lines_of<'a>(rows: &'a [(String, Vec<String>)], pane: &str) -> &'a [String] {
    &rows.iter().find(|(id, _)| id == pane).unwrap_or_else(|| panic!("no row for {pane}")).1
}

#[rustfmt::skip]
fn head(line: &str, n: usize) -> String {
    line.chars().take(n).collect()
}

#[rustfmt::skip]
#[test]
fn nested_rows_draw_the_tree_connectors_without_moving_the_text() {
    let rows = drawn(plan_terminals());
    for (pane, n, first) in [("t1", 3, " ● "), ("t2", 3, " ├ "), ("t3", 4, " │ └"), ("t4", 3, " ├ "), ("t5", 3, " └ "),
    ] {
        assert_eq!(head(&lines_of(&rows, pane)[0], n), first, "{pane}");
    }
    for (pane, second) in [("t1", "   claude"), ("t2", " │   codex"), ("t3", " │     codex"), ("t4", " │   codex"),] {
        assert_eq!(lines_of(&rows, pane)[1], second, "{pane}");
    }
    assert_eq!(lines_of(&rows, "t5").len(), 1, "helper has no reporter");

    // The last child's later line has no connector of its own.
    let mut terms = plan_terminals();
    terms.truncate(4);
    let rows = drawn(terms);
    assert_eq!(head(&lines_of(&rows, "t4")[0], 3), " └ ");
    assert_eq!(lines_of(&rows, "t4")[1], "     codex");
    assert!(!lines_of(&rows, "t4")[1].contains('│'));
}

#[rustfmt::skip]
#[test]
fn a_connector_never_continues_from_one_space_into_the_next() {
    let space = |address: &str, name: &str| {
        let mut parent = agent(address, "working");
        parent.name = Some(name.into());
        parent.labels.insert("herdr.space".into(), name.into());
        parent
    };
    let rows = drawn(vec![space("t1", "a"), worker(("t2", "w-a"), "t1", Some("working"), "codex", 1), space("t3", "b"),
        worker(("t4", "w-b"), "t3", Some("working"), "codex", 1)]);
    assert_eq!(head(&lines_of(&rows, "t2")[0], 3), " └ ");
    assert_eq!(lines_of(&rows, "t2")[1], "     codex");
    assert_eq!(head(&lines_of(&rows, "t4")[0], 3), " └ ");
}

#[rustfmt::skip]
#[test]
fn indent_cells_carry_no_style_and_connectors_keep_the_secondary_style() {
    use ratatui::style::Color;
    let snapshot = project_with_options(&view(plan_terminals(), vec![]), Some("t1"), NEST).snapshot;
    let shell = config(Spaces, true);
    let rows = super::panel_rows(&snapshot, &shell, &Default::default()).into_iter().filter_map(|row| match row {
            PanelRow::Agent(row) => Some(row),
            PanelRow::Space { .. }
            | PanelRow::HelperSummary { .. }
            | PanelRow::PinnedHeader { .. }
            | PanelRow::IdleHeader { .. } => None, }).collect::<Vec<_>>();
    let plain = rows.iter().find(|row| row.pane_id == "t1").unwrap();
    let rendered = buffer(plain, &shell, 40);
    for (x, y) in [(0, 0), (0, 1), (1, 1), (2, 1)] {
        let cell = &rendered[(x, y)];
        assert_eq!(cell.symbol(), " ", "({x},{y})");
        assert_eq!(cell.fg, Color::Reset, "({x},{y})");
        assert!(cell.modifier.is_empty(), "({x},{y})");
    }
    assert_eq!(rendered[(3, 1)].symbol(), "c");

    let nested = rows.iter().find(|row| row.pane_id == "t2").unwrap();
    let rendered = buffer(nested, &shell, 40);
    for (x, y, glyph) in [(1, 0, "├"), (1, 1, "│")] {
        assert_eq!(rendered[(x, y)].symbol(), glyph);
        assert_eq!(rendered[(x, y)].fg, shell.palette.overlay0);
    }
}
