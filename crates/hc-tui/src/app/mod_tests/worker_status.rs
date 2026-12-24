//! App-only worker status behavior: the waiting overlay and urgency
//! propagation into parent dots, ordering and navigation. The underlying
//! hidden/flat status mapping is pinned in `project_worker_tests.rs`.
use super::agent_fixtures::spaced;
use super::worker_popup::row_app;
use super::*;
use crate::chrome::status::AgentStatus;
use crate::config::AgentPanelSortConfig;
use crate::sidebar::fixture::{agent, status};
use crate::test_workers::unseen;
use crate::waiting::{Fingerprint, Verdict};
use hc_proto::terminal::{Foreground, Terminal};

#[rustfmt::skip]
fn parent(word: &str) -> Terminal {
    let mut parent = spaced("t3", "S", 0);
    parent.status = Some(status(word));
    parent
}
#[rustfmt::skip]
fn worker(address: &str, parent: &str, word: &str, created_ms: u64) -> Terminal {
    let mut worker = agent(address, word);
    worker.created_ms = created_ms;
    worker.parent = Some(parent.into());
    worker.name = Some(format!("name-{address}"));
    worker.foreground = Some(Foreground { pid: 4242, name: "codex".into(), argv: vec!["codex".into()],
        cwd: "/home/user/proj".into(), });
    worker
}
#[rustfmt::skip]
fn app_of(terms: Vec<Terminal>) -> App {
    let mut app = row_app(terms, vec![]);
    app.focused = Some("t3".into());
    app.refresh_projection();
    app
}
#[rustfmt::skip]
fn status_of(app: &App, id: &str) -> AgentStatus {
    app.projection.snapshot.agents.iter().find(|a| a.pane_id == id).unwrap().agent_status
}
#[rustfmt::skip]
fn dots(app: &App) -> (AgentStatus, AgentStatus) {
    let snapshot = &app.projection.snapshot;
    (snapshot.tabs[0].agent_status, snapshot.workspaces[0].agent_status)
}
#[rustfmt::skip]
fn verdict(app: &mut App, id: &str, waiting: bool) {
    let terminal = app.view.inventory.get(id).unwrap();
    app.waiting.insert(id.to_owned(), Verdict { fingerprint: Fingerprint::of(terminal).unwrap(), waiting,
            candidate: false, probed_at: std::time::Instant::now(), reprobe: false, });
    app.apply_waiting_overlay();
}

#[rustfmt::skip]
#[tokio::test]
async fn waiting_never_surfaces_done_and_error_reaches_the_parents_dots() {
    let mut app = app_of(vec![parent("idle"), unseen(worker("t5", "t3", "done", 1), 5)]);
    verdict(&mut app, "t5", true);
    assert_eq!(status_of(&app, "t5"), AgentStatus::Waiting);
    verdict(&mut app, "t5", false);
    assert_eq!(status_of(&app, "t5"), AgentStatus::Idle);

    for mut worker in [worker("t5", "t3", "error", 1), worker("t5", "t3", "working", 1),] {
        if worker.status.as_ref().is_some_and(|status| status.state == "working")
        {
            worker.records.insert("review".into(), status("error"));
        }
        let app = app_of(vec![parent("idle"), worker]);
        assert_eq!(status_of(&app, "t5"), AgentStatus::Error);
        assert_eq!(dots(&app), (AgentStatus::Error, AgentStatus::Error));
    }
}

#[rustfmt::skip]
#[tokio::test]
async fn a_parent_with_a_blocked_grandchild_sorts_with_the_blocked_rows_and_navigation_agrees() {
    let mut other = spaced("t9", "U", 5);
    other.status = Some(status("working"));
    let mut app = app_of(vec![parent("idle"), worker("t5", "t3", "idle", 1), worker("t6", "t5", "blocked", 2), other]);
    app.shell.agent_panel_sort = AgentPanelSortConfig::Priority;
    app.refresh_projection();
    let order = ["t3", "t5", "t6", "t9"];
    assert_eq!(crate::chrome::agents::ordered_agent_pane_ids(&app.projection.snapshot, AgentPanelSortConfig::Priority),
        order
    );
    let targets = crate::chrome::endpoints::online_agent_targets(&app.projection.endpoints,
        &app.projection.active_endpoint_id, None, &app.shell, app.agent_folds());
    assert_eq!(targets.iter().map(|target| target.pane_id.as_str()).collect::<Vec<_>>(), order);
}
