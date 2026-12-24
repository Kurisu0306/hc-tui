//! Keeping a hidden worker: it joins its parent's space with a new tab,
//! promoting a folder space on the way, whichever space has focus and
//! whichever dialog it is kept from.
use super::agent_fixtures::spaced;
use super::floats::operations;
use super::image_paste::{core_id, settle};
use super::keep_folder::{
    inventory_of, is_minted, methods, reformed_folder_app, seed_stored_folder_adoption, serve,
};
use super::worker_popup::{child, press, row_app};
use super::*;
use crate::sidebar::fixture::{agent, machine};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[rustfmt::skip]
const JOIN: [&str; 5] = ["terminal.get", "terminal.label", "doc.get", "doc.set", "terminal.keep",];

fn folder_app() -> App {
    let mut app = row_app(vec![agent("t3", "working"), child("t5", "t3", 1)], vec![]);
    app.focused = Some("t3".into());
    app.refresh_projection();
    app
}

#[rustfmt::skip]
fn other_space_app(parent: hc_proto::terminal::Terminal) -> App {
    let mut app = row_app(vec![parent, child("t5", "t3", 1), spaced("t9", "U", 2)], vec![]);
    app.focused = Some("t9".into());
    app.refresh_projection();
    app
}

#[rustfmt::skip]
async fn keep_through_popup(app: &mut App, doc: Value) -> (Vec<(String, Value)>, Value) {
    let rx = operations(app);
    core_id(app, "core-fake-1");
    let server = serve(rx, inventory_of(app), doc);
    app.open_worker_popup("t5".into());
    draw_to(app, 120, 40);
    assert_eq!(app.worker_popup_terminal(), Some("t5"));
    let keep = app.hit_map.extra.popup_buttons.expect("buttons").keep;
    press(app, keep);
    assert!(app.popup.is_none() && app.notice.is_none());
    settle(app).await;
    server.await.unwrap()
}

#[rustfmt::skip]
fn adoption_of(app: &App, space: &str, tab: &str) -> Value {
    let snapshot = &app.projection.snapshot;
    json!({"schema":1,"adoptions":{crate::project::layout_key(None,&snapshot.workspaces[0].workspace_id):crate::structure::Adoption{
        space:space.into(),name:"proj".into(),
        tabs:BTreeMap::from([(crate::project::layout_key(None,&snapshot.tabs[0].tab_id),tab.into())]),
        ..Default::default()}}})
}

#[rustfmt::skip]
fn label<'a>(calls: &'a [(String, Value)], terminal: &str) -> &'a Value {
    &calls.iter().rev().find(|(m, p)| m == "terminal.label" && p["terminal"] == terminal)
        .unwrap_or_else(|| panic!("no label for {terminal}")).1["labels"]
}

#[rustfmt::skip]
#[tokio::test]
async fn keep_from_a_folder_space_agrees_or_writes_one_readable_adoption() {
    // An existing adoption wins, and the parent and worker both join it.
    let mut app = folder_app();
    let stored = adoption_of(&app, "agreed", "agreed-tab");
    let (calls, doc) = keep_through_popup(&mut app, stored).await;
    assert_eq!(label(&calls, "t3"), &json!({"herdr.space":"agreed","herdr.tab":"agreed-tab"}));
    assert_eq!(label(&calls, "t5")["herdr.space"], "agreed");
    assert!(is_minted(&label(&calls, "t5")["herdr.tab"]));
    assert!(label(&calls, "t5").get("herdr.seen").is_none());
    assert_eq!(doc["focus"], "t5");
    assert!(methods(&calls).starts_with(&["terminal.get", "doc.get", "doc.set"]));

    // With no stored adoption the proposal keeps the folder's readable name,
    // one space and two distinct tabs.
    let (calls, doc) = keep_through_popup(&mut folder_app(), Value::Null).await;
    let adoption = doc["adoptions"].as_object().unwrap().values().next().unwrap();
    assert_eq!(adoption["name"], "proj");
    assert_eq!(adoption["tabs"].as_object().unwrap().len(), 1);
    assert_eq!(label(&calls, "t3")["herdr.space"], adoption["space"]);
    assert_eq!(label(&calls, "t5")["herdr.space"], adoption["space"]);
    assert_ne!(label(&calls, "t3")["herdr.tab"], label(&calls, "t5")["herdr.tab"]);
}

/// Hidden-worker keep shares the creation promotion path: the re-formed
/// folder's parent must not join the still-live previous generation's tab.
#[rustfmt::skip]
#[tokio::test]
async fn keep_in_a_reformed_folder_space_avoids_the_live_previous_generations_tab() {
    let mut app = reformed_folder_app(vec![child("t5", "t3", 1)]);
    let stored = seed_stored_folder_adoption(&mut app);
    let (calls, _) = keep_through_popup(&mut app, stored).await;
    let parent = label(&calls, "t3");
    assert_eq!(parent["herdr.space"], "agreed");
    assert_ne!(parent["herdr.tab"], "stored-tab");
    assert!(is_minted(&parent["herdr.tab"]));
    let worker = label(&calls, "t5");
    assert_eq!(worker["herdr.space"], "agreed");
    assert_ne!(worker["herdr.tab"], "stored-tab");
    assert!(is_minted(&worker["herdr.tab"]));
    assert_ne!(worker["herdr.tab"], parent["herdr.tab"]);
}

#[rustfmt::skip]
#[tokio::test]
async fn keep_targets_the_parents_space_and_joins_a_space_that_has_an_id() {
    let mut app = other_space_app(spaced("t3", "S", 0));
    let (calls, doc) = keep_through_popup(&mut app, Value::Null).await;
    assert_eq!(methods(&calls), JOIN);
    assert_eq!(label(&calls, "t5")["herdr.space"], "S", "not focused U");
    assert!(is_minted(&label(&calls, "t5")["herdr.tab"]));
    assert_eq!(doc["focus"], "t5");
    assert!(doc["active"].get(crate::project::layout_key(None, "space:1:S")).is_some());

    // A labelled default-tab space and an app-document space are joined as
    // they are: no member relabelling and no adoption, even when a split
    // would promote them.
    for with_doc in [false, true] {
        let parent = if with_doc {
            agent("t3", "working")
        } else {
            let mut parent = agent("t3", "working");
            parent.labels.insert("herdr.space".into(), "S".into());
            parent
        };
        let mut app = other_space_app(parent);
        if with_doc {
            app.view.documents_mut().insert(hc_proto::watch::DocKey { machine: None, name: "herdr-app".into() },
                Arc::new(hc_proto::watch::Document {
                    value: json!({"spaces":[{"id":"S","name":"S","folder":"/home/user/proj","tabs":[{"id":"tab","root":{"type":"block","content":{"terminal":"t3"}}}]}]}),
                    version: 1,..Default::default()
                }));
            app.refresh_projection();
        }
        let (calls, doc) = keep_through_popup(&mut app, Value::Null).await;
        assert_eq!(methods(&calls), JOIN, "with_doc={with_doc}");
        assert_eq!(label(&calls, "t5")["herdr.space"], "S");
        assert!(doc.get("adoptions").is_none_or(|a| a.as_object().unwrap().is_empty()));
    }
}

#[rustfmt::skip]
#[tokio::test]
async fn peek_keep_uses_the_worker_path_only_while_the_worker_is_hidden() {
    let enter = term_key(hc_vt::Key::Enter, hc_vt::Mods::NONE, hc_vt::Action::Press);
    let mut app = other_space_app(spaced("t3", "S", 0));
    let rx = operations(&mut app);
    core_id(&mut app, "core-fake-1");
    let server = serve(rx, inventory_of(&app), Value::Null);
    app.open_peek("t5".into());
    assert!(app.peek_key(&enter) && app.notice.is_none());
    settle(&mut app).await;
    let (calls, _) = server.await.unwrap();
    assert_eq!(methods(&calls), JOIN);
    assert_eq!(label(&calls, "t5")["herdr.space"], "S", "the parent's space");

    // If another client already kept it, today's ordinary path applies.
    let mut app = other_space_app(spaced("t3", "S", 0));
    let rx = operations(&mut app);
    core_id(&mut app, "core-fake-1");
    app.open_peek("t5".into());
    super::worker_fixture::edit_inventory(&mut app, |terms| {
        let worker = terms.iter_mut().find(|t| t.address == "t5").unwrap();
        worker.labels.insert("herdr.space".into(), "S".into());
        worker.labels.insert("herdr.tab".into(), "kept".into());
    });
    app.refresh_projection();
    let server = serve(rx, inventory_of(&app), Value::Null);
    assert!(app.peek_key(&enter));
    settle(&mut app).await;
    let (calls, _) = server.await.unwrap();
    assert_eq!(methods(&calls), JOIN);
    assert_eq!(label(&calls, "t5")["herdr.space"], "U", "the focused space");
}

#[rustfmt::skip]
#[tokio::test]
async fn keep_of_a_remote_worker_writes_only_that_machines_keys() {
    let mut app = row_app(vec![agent("t1", "working"), agent("host-a/t3", "working"),
            child("host-a/t5", "host-a/t3", 1),], vec![machine("host-a", "connected")]);
    app.focused = Some("host-a/t3".into());
    app.refresh_projection();
    let rx = operations(&mut app);
    core_id(&mut app, "core-fake-1");
    let server = serve(rx, inventory_of(&app), Value::Null);
    app.open_worker_popup("host-a/t5".into());
    draw_to(&mut app, 120, 40);
    let keep = app.hit_map.extra.popup_buttons.expect("buttons").keep;
    press(&mut app, keep);
    assert!(app.notice.is_none());
    settle(&mut app).await;
    let (calls, doc) = server.await.unwrap();
    assert_eq!(calls[0].1["terminal"], "host-a/t5");
    let labelled = calls.iter().filter(|(m, _)| m == "terminal.label").map(|(_, p)| p["terminal"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(labelled, ["host-a/t3", "host-a/t5"], "no local terminal");
    for section in ["adoptions", "tabs", "order", "active"] {
        let keys = doc[section].as_object().expect(section);
        assert!(!keys.is_empty() && keys.keys().all(|key| key.starts_with("6:host-a/")), "{section}: {keys:?}");
    }
}

#[rustfmt::skip]
async fn keep_after(change: impl FnOnce(&mut App)) {
    let mut app = other_space_app(spaced("t3", "S", 0));
    operations(&mut app);
    core_id(&mut app, "core-fake-1");
    app.open_worker_popup("t5".into());
    draw_to(&mut app, 120, 40);
    change(&mut app);
    app.refresh_projection();
    draw_to(&mut app, 120, 40);
    let keep = app.hit_map.extra.popup_buttons.expect("buttons").keep;
    press(&mut app, keep);
    let notice = app.notice.as_ref().expect("a notice");
    assert_eq!(notice.title, "Keep unavailable");
    assert_eq!(app.pending_actions, 0);
    assert_eq!(app.worker_popup_terminal(), Some("t5"));
}

#[rustfmt::skip]
#[tokio::test]
async fn keep_is_refused_when_the_parent_left_or_the_worker_was_already_kept() {
    keep_after(|app| { super::worker_fixture::edit_inventory(app, |terms| terms.retain(|t| t.address != "t3")) }).await;
    keep_after(|app| { super::worker_fixture::edit_inventory(app, |terms| {
            let worker = terms.iter_mut().find(|t| t.address == "t5").unwrap();
            worker.labels.insert("herdr.space".into(), "S".into());
            worker.labels.insert("herdr.tab".into(), "kept".into());
        })
    }).await;
}
