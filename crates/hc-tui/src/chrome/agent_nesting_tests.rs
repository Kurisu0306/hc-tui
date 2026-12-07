//! Nested worker rows: a worker under its parent's row in the grouped panel.

use crate::chrome::agent_tree_fixture::{NEST, config, entries};
use crate::chrome::snapshot::ClientShellSnapshot;
use crate::config::AgentPanelSortConfig;
use crate::project::project_with_options;
use crate::sidebar::fixture::{agent, term, view};
use crate::structure::ReadOptions;

/// `t3` in space `S`, and its unplaced worker `t5`.
#[rustfmt::skip]
fn parent_and_worker(opts: ReadOptions) -> ClientShellSnapshot {
    let mut parent = agent("t3", "idle");
    parent.labels.insert("herdr.space".into(), "S".into());
    let mut worker = agent("t5", "idle");
    worker.parent = Some("t3".into());
    worker.name = Some("worker-1".into());
    worker.created_ms = 1;
    project_with_options(&view(vec![parent, worker], vec![]), Some("t3"), opts).snapshot
}

#[rustfmt::skip]
#[test]
fn the_grouped_panel_nests_a_worker_under_its_parent() {
    use AgentPanelSortConfig::{Priority, Spaces};
    let snapshot = parent_and_worker(NEST);
    // One space draws no header.
    for (sort, headers, expected) in [(Spaces, true, vec!["t3 d0", "t5 d1"]),
        (Spaces, false, vec!["t3 d0", "t5 d1"]), (Priority, true, vec!["t3 d0", "t5 d0"]),] {
        assert_eq!(entries(&snapshot, &config(sort, headers)), expected, "{sort:?} headers={headers}");
    }
    // The same projection renders flat when the panel flag is off.
    let mut off = config(Spaces, true);
    off.nest_worker_terminals = false;
    assert_eq!(entries(&snapshot, &off), ["t3 d0", "t5 d0"]);

    // With the structure flag off all the way, the worker keeps its own
    // fallback group.
    let flat = parent_and_worker(ReadOptions::default());
    assert_eq!(entries(&flat, &config(Spaces, true)), ["[S]", "t3 d0", "[proj]", "t5 d0"]);
}

#[rustfmt::skip]
#[test]
fn only_a_worker_whose_placed_parent_has_no_tab_of_its_own_nests() {
    // The parent exists but is not an agent row: the worker is not nested
    // under the sibling agent that merely shares its space.
    let mut shell = term("t3");
    shell.labels.insert("herdr.space".into(), "S".into());
    shell.labels.insert("herdr.tab".into(), "shell".into());
    shell.created_ms = 2;
    let mut sibling = agent("t4", "idle");
    sibling.labels.insert("herdr.space".into(), "S".into());
    sibling.labels.insert("herdr.tab".into(), "work".into());
    sibling.created_ms = 1;
    let mut worker = agent("t5", "idle");
    worker.parent = Some("t3".into());
    worker.created_ms = 2;
    let snapshot = project_with_options(&view(vec![shell, sibling, worker], vec![]), Some("t4"), NEST).snapshot;
    assert_eq!(entries(&snapshot, &config(AgentPanelSortConfig::Spaces, true)), ["t4 d0", "t5 d0"]);

    // A child with its own placement is never hidden or nested.
    let labelled = |address: &str, tab: &str, created_ms: u64| {
        let mut terminal = agent(address, "idle");
        terminal.labels.insert("herdr.space".into(), "S".into());
        terminal.labels.insert("herdr.tab".into(), tab.into());
        terminal.created_ms = created_ms;
        terminal
    };
    let mut child = labelled("t4", "two", 1);
    child.parent = Some("t3".into());
    let snapshot = project_with_options(&view(vec![labelled("t3", "one", 0), child], vec![]), Some("t3"), NEST)
    .snapshot;
    assert_eq!(entries(&snapshot, &config(AgentPanelSortConfig::Spaces, true)), ["t3 d0", "t4 d0"]);
}
