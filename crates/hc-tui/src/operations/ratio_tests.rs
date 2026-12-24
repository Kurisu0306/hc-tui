use super::tests::{edit, hello, next, request, store};
use super::*;
use crate::{structure::Tree, testcore};
use hc_proto::frame::Frame;
use serde_json::{Value, json};

fn drag_and_tree() -> (Edit, Tree) {
    let visible = Tree::split(Tree::pane("t1"), Tree::pane("t2"), false, 0.5);
    let mut drag = edit(Change::Ratio {
        expected: visible.clone(),
        path: vec![],
        ratio: 0.7,
    });
    drag.fallback = visible.clone();
    drag.incarnations = BTreeMap::from([("t1".into(), 1), ("t2".into(), 2)]);
    (drag, visible)
}

async fn read_tree(core: &mut testcore::FakeCore, key: &str, root: &Tree, version: u64) {
    let read = next(core, "doc.get").await;
    core.reply(
        &read["id"],
        json!({"version": version, "value": {"schema": 1, "tabs": {key: {"root": root}}}}),
    )
    .await;
}

async fn error(core: &mut testcore::FakeCore, call: &Value, kind: &str) {
    let reply = json!({"jsonrpc": "2.0", "id": call["id"], "error": {
        "code": -32000, "message": kind, "data": {"kind": kind}
    }});
    core.send(&Frame::data(0, serde_json::to_vec(&reply).unwrap()).encode())
        .await;
}

async fn lookup(core: &mut testcore::FakeCore, id: &str) -> Value {
    let call = next(core, "terminal.get").await;
    assert_eq!(call["params"]["terminal"], id);
    call
}

async fn record(core: &mut testcore::FakeCore, call: &Value, state: &str) {
    let mut terminal = testcore::minimal_terminal();
    terminal["address"] = call["params"]["terminal"].clone();
    terminal["state"] = json!(state);
    core.reply(&call["id"], terminal).await;
}

async fn result(store: &mut Store) -> Result<Outcome, String> {
    tokio::time::timeout(testcore::DEADLINE, store.results.recv())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn drag_prunes_only_core_confirmed_gone_leaves_and_writes_the_ratio() {
    let (mut store, mut core) = store();
    let (drag, visible) = drag_and_tree();
    let key = drag.tab.clone();
    let server = tokio::spawn(async move {
        hello(&mut core, &["doc.get", "doc.set", "terminal.get"]).await;
        let root = ["t3", "t4", "t5"].into_iter().fold(visible, |root, id| {
            Tree::split(root, Tree::pane(id), true, 0.5)
        });
        read_tree(&mut core, &key, &root, 4).await;
        let call = lookup(&mut core, "t3").await;
        error(&mut core, &call, "not_found").await;
        let call = lookup(&mut core, "t4").await;
        error(&mut core, &call, "removed").await;
        let call = lookup(&mut core, "t5").await;
        record(&mut core, &call, "finished").await;
        let write = next(&mut core, "doc.set").await;
        assert_eq!(write["params"]["version"], 4);
        let document = Document::decode(write["params"]["value"].clone()).unwrap();
        assert_eq!(
            document.tabs[&key].root,
            Some(Tree::split(Tree::pane("t1"), Tree::pane("t2"), false, 0.7))
        );
        core.reply(&write["id"], json!({"version": 5})).await;
    });
    store.submit(request(Action::Edit(drag))).unwrap();
    let outcome = result(&mut store).await;
    drop(store);
    server.await.unwrap();
    assert_eq!(outcome.unwrap().unwrap_written().version, 5);
}

#[tokio::test]
async fn drag_rechecks_after_a_conflict_and_preserves_a_new_live_split() {
    rejected_drag_after_conflict(false).await;
}

#[tokio::test]
async fn drag_rechecks_after_a_conflict_and_preserves_an_unreachable_split() {
    rejected_drag_after_conflict(true).await;
}

async fn rejected_drag_after_conflict(unreachable: bool) {
    let (mut store, mut core) = store();
    let (drag, visible) = drag_and_tree();
    let key = drag.tab.clone();
    let server = tokio::spawn(async move {
        hello(&mut core, &["doc.get", "doc.set", "terminal.get"]).await;
        // Matching topology goes straight to doc.set without terminal.get.
        read_tree(&mut core, &key, &visible, 4).await;
        let write = next(&mut core, "doc.set").await;
        error(&mut core, &write, "conflict").await;

        // Another client added this pane after the drag grabbed its inventory.
        let id = if unreachable { "host-a/t3" } else { "t3" };
        let root = Tree::split(visible, Tree::pane(id), true, 0.5);
        read_tree(&mut core, &key, &root, 5).await;
        let call = lookup(&mut core, id).await;
        if unreachable {
            error(&mut core, &call, "unavailable").await;
        } else {
            record(&mut core, &call, "live").await;
        }
        assert!(core.try_read_frame().await.is_none(), "must not write");
    });
    store.submit(request(Action::Edit(drag))).unwrap();
    let outcome = result(&mut store).await;
    drop(store);
    server.await.unwrap();
    assert_eq!(
        outcome.err().unwrap(),
        "Split topology changed; start the drag again"
    );
}
