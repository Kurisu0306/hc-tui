//! Waiting over a `working` word never decides an alert: the flip to
//! Waiting and back raises none, and a completion that arrives while the
//! pane shows Waiting is validated against the status Waiting stands in
//! for, so a real completion still alerts.
use super::waiting::agent_status_of;
use super::waiting_working::{claude, land};
use super::*;
use crate::app::notifications::{NotificationEvent, NotificationKind};
use crate::chrome::snapshot::ClientEndpointId;
use crate::chrome::status::AgentStatus;

fn alert_count(app: &App) -> usize {
    usize::from(app.notifications.visible.is_some())
        + app.notifications.queued.len()
        + app.notifications.pending.len()
}

/// Republish `t1` of `m4s2::app_alerts` (an unseen pane on an inactive
/// tab, so a real completion alerts) as Claude on `working` with `msg`.
fn publish_claude(app: &mut App, msg: &str) -> hc_proto::terminal::Terminal {
    let mut terms: Vec<_> = app.view.inventory.terminals().values().cloned().collect();
    let term = terms.iter_mut().find(|t| t.address == "t1").unwrap();
    let pid = claude("t1", "working", msg, 4242);
    term.status = pid.status;
    term.foreground = pid.foreground;
    let published = term.clone();
    let seq = app.view.inventory.seq() + 1;
    app.view.inventory_mut().replace(seq, terms);
    app.reconcile_published_view();
    published
}

#[tokio::test]
async fn the_overlay_flip_fires_no_alert() {
    let mut app = super::m4s2::app_alerts();
    publish_claude(&mut app, "Review the parser");
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Working);
    // The turn ends with background tasks left: the word stays
    // `working`, the overlay flips to Waiting.
    let shells = publish_claude(&mut app, "2 shells still running");
    land(&mut app, &shells, true);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    publish_claude(&mut app, "2 shells still running");
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    assert_eq!(alert_count(&app), 0, "the flip to Waiting alerted");
    // And back: a new turn whose probe says `busy` flips it to Working,
    // without an alert either.
    let turn = publish_claude(&mut app, "Review the parser");
    land(&mut app, &turn, false);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Working);
    assert_eq!(alert_count(&app), 0, "the flip back alerted");
    // Control: a real completion on the same pane does alert.
    super::m4s2::publish_word(&mut app, "t1", "done", 2);
    assert_eq!(alert_count(&app), 1, "this fixture never alerts");
}

/// A completion alert for `pane_id` on the local machine.
fn finished(pane_id: &str) -> NotificationEvent {
    NotificationEvent {
        kind: NotificationKind::Finished,
        title: "Agent finished".into(),
        body: None,
        sound: None,
        agent: None,
        endpoint_id: ClientEndpointId::Local,
        workspace_id: None,
        tab_id: None,
        pane_id: Some(pane_id.into()),
    }
}

#[tokio::test]
async fn a_completion_that_arrives_under_waiting_is_not_decided_by_it() {
    let mut app = super::m4s2::app_alerts();
    publish_claude(&mut app, "Review the parser");
    let shells = publish_claude(&mut app, "2 shells still running");
    land(&mut app, &shells, true);
    assert_eq!(agent_status_of(&app, "t1"), AgentStatus::Waiting);
    assert_eq!(alert_count(&app), 0, "the flip to Waiting alerted");
    // A completion whose evidence the snapshot does not show yet. Under
    // the overlay the pane is still Working, which means "wait for the
    // next snapshot"; read as Waiting it would drop as stale.
    app.receive_notification(finished("t1"), None, std::time::Instant::now());
    assert!(
        app.notifications.visible.is_none(),
        "shown before its evidence"
    );
    assert_eq!(
        app.notifications.pending.len(),
        1,
        "the Waiting overlay dropped a pending completion"
    );
    // The real completion lands: exactly one toast shows.
    super::m4s2::publish_word(&mut app, "t1", "done", 2);
    assert!(
        app.notifications.visible.is_some(),
        "the completion never showed"
    );
    assert_eq!(alert_count(&app), 1);
}
