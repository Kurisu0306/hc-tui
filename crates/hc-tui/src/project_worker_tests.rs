//! Hidden workers through the projection: each gets an agent row carrying
//! its parent's ids, and no pane or layout of its own.
use super::*;
use crate::sidebar::fixture::{agent, status, term};
use crate::structure::ReadOptions;
use crate::test_workers::{NEST, plain_worker, unseen, view_with_app_doc, worker};
use hc_proto::terminal::Terminal;

#[rustfmt::skip]
fn worker_agent(address: &str, parent: &str, name: &str, word: &str, created_ms: u64) -> Terminal {
    worker((address, name), parent, Some(word), "codex", created_ms)
}

#[rustfmt::skip]
fn projection(terms: Vec<Terminal>, tabs: &[(&str, &str)], opts: ReadOptions) -> Projection {
    project_with_options(&view_with_app_doc(terms, vec![], tabs), Some("t3"), opts)
}

#[rustfmt::skip]
fn agent_ids(projection: &Projection) -> Vec<&str> {
    projection.snapshot.agents.iter().map(|agent| agent.pane_id.as_str()).collect()
}

#[rustfmt::skip]
fn agent_row<'a>(projection: &'a Projection, address: &str) -> &'a crate::chrome::snapshot::ClientShellAgent {
    projection.snapshot.agents.iter().find(|agent| agent.pane_id == address)
        .unwrap_or_else(|| panic!("no row for {address}"))
}

#[rustfmt::skip]
#[test]
fn worker_rows_follow_their_parent_and_carry_no_pane_or_layout() {
    let mut dead = plain_worker("t8", "t3", "dead", 4);
    dead.state = "finished".into();
    let projection = projection(vec![agent("t3", "working"), worker_agent("t5", "t3", "five", "blocked", 1),
            worker_agent("t6", "t3", "six", "idle", 2), worker_agent("t7", "t5", "seven", "idle", 3), dead,
            plain_worker("t9", "t3", "plain", 5),], &[("tab", "t3")], NEST);
    assert_eq!(agent_ids(&projection), ["t3", "t5", "t7", "t6", "t9"]);
    assert_eq!(projection.snapshot.workspaces.len(), 1);

    let parent = agent_row(&projection, "t3");
    let row = agent_row(&projection, "t5");
    assert!(row.worker_popup && !parent.worker_popup);
    assert_eq!((&row.workspace_id, &row.tab_id), (&parent.workspace_id, &parent.tab_id));
    assert_eq!(row.name.as_deref(), Some("five"));
    assert_eq!(row.parent.as_deref(), Some("t3"));
    assert_eq!(parent.parent, None);
    assert_eq!(row.agent_status, AgentStatus::Blocked);
    assert!(!row.focused);
    assert!(projection.snapshot.panes.iter().all(|pane| pane.pane_id != "t5"));
    assert!(projection.layouts.values().all(|layout| { !layout.root.as_ref().unwrap().terminals()
            .contains(&"t5".to_string())
    }));

    // A worker that is no reporter still gets a reachable Unknown row.
    let plain = agent_row(&projection, "t9");
    assert!(plain.worker_popup);
    assert_eq!(plain.agent_status, AgentStatus::Unknown);
}

#[rustfmt::skip]
#[test]
fn a_worker_of_a_non_agent_member_still_nests_after_it() {
    let projection = projection(vec![term("t3"), agent("t4", "idle"), worker_agent("t5", "t3", "five", "working", 1),],
        &[("tab", "t3"), ("x", "t4")], NEST);
    assert_eq!(agent_ids(&projection), ["t5", "t4"]);
    let row = agent_row(&projection, "t5");
    assert_eq!(row.tab_id, projection.snapshot.panes.iter().find(|pane| pane.pane_id == "t3").unwrap().tab_id);
}

#[rustfmt::skip]
#[test]
fn a_hidden_workers_words_read_as_the_app_reads_a_child_with_no_pane() {
    let mut beside = worker_agent("t8", "t3", "beside", "working", 3);
    beside.records.insert("review".into(), status("error"));
    let terms = vec![agent("t3", "idle"), unseen(worker_agent("t5", "t3", "finished", "done", 1), 5),
        worker_agent("t6", "t3", "broken", "error", 2), beside, worker_agent("t9", "t3", "ready", "ready", 4),];
    let hidden = projection(terms.clone(), &[("tab", "t3")], NEST);
    let flat = projection(terms, &[("tab", "t3")], ReadOptions::default());
    for (address, hidden_status, flat_status) in [("t5", AgentStatus::Idle, AgentStatus::Done),
        ("t6", AgentStatus::Error, AgentStatus::Error), ("t8", AgentStatus::Error, AgentStatus::Error),
        ("t9", AgentStatus::Idle, AgentStatus::Done),] {
        assert_eq!(agent_row(&hidden, address).agent_status, hidden_status, "{address} hidden");
        assert_eq!(agent_row(&flat, address).agent_status, flat_status, "{address} flat");
    }
}
