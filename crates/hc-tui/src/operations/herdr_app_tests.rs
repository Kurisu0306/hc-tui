use super::herdr_app::{Registration, patch_document};
use super::tests::*;
use super::*;
use crate::testcore;
use serde_json::json;

fn reg(machine: Option<&str>, terminal: &str, new_space: Option<(&str, &str)>) -> Registration {
    Registration {
        machine: machine.map(str::to_owned),
        local_terminal: terminal.to_owned(),
        raw_space: "sp1".into(),
        raw_tab: "tb1".into(),
        tab_name: String::new(),
        new_space: new_space.map(|(n, f)| (n.to_owned(), f.to_owned())),
    }
}

#[test]
fn patch_bootstraps_null_only_at_version_zero() {
    let r = reg(None, "t7", Some(("acme-shop", "/home/user/acme-shop")));
    let patched = patch_document(serde_json::Value::Null, 0, &r)
        .unwrap()
        .expect("should write");
    assert_eq!(patched["spaces"][0]["id"], "sp1");
    assert_eq!(patched["spaces"][0]["name"], "acme-shop");
    assert_eq!(patched["spaces"][0]["folder"], "/home/user/acme-shop");
    assert_eq!(
        patched["spaces"][0]["tabs"][0]["root"]["children"][0]["content"]["terminal"],
        "t7"
    );

    let err = patch_document(serde_json::Value::Null, 3, &r).unwrap_err();
    assert!(err.contains("deleted"));
}

#[test]
fn patch_preserves_unknown_fields_and_appends_tab() {
    let existing = json!({
        "futureTop": 42,
        "spaces": [{
            "id": "sp1",
            "name": "acme-shop",
            "folder": "/home/user/acme-shop",
            "customSpace": true,
            "tabs": [{
                "id": "tb0",
                "name": "existing",
                "customTab": "keep",
                "root": {
                    "type": "row",
                    "children": [{
                        "type": "block",
                        "content": { "terminal": "t1" },
                        "size": { "weight": 1.0 }
                    }]
                }
            }]
        }]
    });
    let mut r = reg(None, "t7", None);
    r.tab_name = "tests".into();
    let patched = patch_document(existing, 5, &r)
        .unwrap()
        .expect("should append tab");
    assert_eq!(patched["futureTop"], 42);
    assert_eq!(patched["spaces"][0]["customSpace"], true);
    assert_eq!(patched["spaces"][0]["tabs"][0]["customTab"], "keep");
    assert_eq!(patched["spaces"][0]["tabs"].as_array().unwrap().len(), 2);
    assert_eq!(patched["spaces"][0]["tabs"][1]["id"], "tb1");
    assert_eq!(patched["spaces"][0]["tabs"][1]["name"], "tests");
    assert_eq!(
        patched["spaces"][0]["tabs"][1]["root"]["children"][0]["content"]["terminal"],
        "t7"
    );
}

#[test]
fn patch_is_idempotent_across_nested_and_floating_blocks() {
    let existing = json!({
        "spaces": [{
            "id": "sp1",
            "name": "acme-shop",
            "folder": "/home/user/acme-shop",
            "tabs": [{
                "id": "tb0",
                "name": "main",
                "root": {
                    "type": "row",
                    "children": [],
                    "floating": [{
                        "type": "block",
                        "content": { "terminal": "t7" }
                    }]
                }
            }]
        }]
    });
    let r = reg(None, "t7", None);
    assert!(patch_document(existing, 2, &r).unwrap().is_none());
}

#[test]
fn patch_fails_closed_when_target_space_missing_or_malformed() {
    let missing = json!({ "spaces": [] });
    let err = patch_document(missing, 2, &reg(None, "t7", None)).unwrap_err();
    assert!(err.contains("not in herdr-app"));

    let malformed = json!({ "spaces": "bad" });
    assert!(patch_document(malformed, 2, &reg(None, "t7", None)).is_err());
}

#[tokio::test]
async fn create_remote_workspace_registers_herdr_app_with_machine_routing() {
    let (mut store, mut core) = store();
    let space_key = crate::project::layout_key(Some("host-a"), "space:6:fresh1");
    let tab_key = crate::project::layout_key(Some("host-a"), "space:6:fresh1/tab:6:fresht");
    let server = tokio::spawn(async move {
        hello(&mut core, &["doc.get", "doc.set", "terminal.run"]).await;

        let read_hc = next(&mut core, "doc.get").await;
        core.reply(&read_hc["id"], json!({"version":1,"value":{"schema":1}}))
            .await;

        let read_hc2 = next(&mut core, "doc.get").await;
        core.reply(&read_hc2["id"], json!({"version":1,"value":{"schema":1}}))
            .await;

        let run = next(&mut core, "terminal.run").await;
        let mut terminal = testcore::minimal_terminal();
        terminal["address"] = json!("host-a/t7");
        terminal["cwd"] = json!("/home/user/acme-shop");
        terminal["labels"] = json!({"herdr.space":"fresh1","herdr.tab":"fresht","herdr.seen":"0"});
        core.reply(&run["id"], terminal).await;

        let read_hc3 = next(&mut core, "doc.get").await;
        core.reply(&read_hc3["id"], json!({"version":1,"value":{"schema":1}}))
            .await;
        let write_hc = next(&mut core, "doc.set").await;
        assert_eq!(write_hc["params"]["name"], "hc-tui");
        core.reply(&write_hc["id"], json!({"version":2})).await;

        // Post-creation herdr-app registration routed to host-a with local "t7".
        let read_app = core.read_request().await;
        assert_eq!(read_app["method"], "doc.get");
        assert_eq!(read_app["params"]["name"], "herdr-app");
        assert_eq!(read_app["params"]["on"], "host-a");
        core.reply(&read_app["id"], json!({"version":0,"value":null}))
            .await;

        let write_app = core.read_request().await;
        assert_eq!(write_app["method"], "doc.set");
        assert_eq!(write_app["params"]["name"], "herdr-app");
        assert_eq!(write_app["params"]["on"], "host-a");
        assert_eq!(write_app["params"]["version"], 0);
        let space = &write_app["params"]["value"]["spaces"][0];
        assert_eq!(space["id"], "fresh1");
        assert_eq!(space["name"], "acme-shop");
        assert_eq!(space["folder"], "/home/user/acme-shop");
        assert_eq!(
            space["tabs"][0]["root"]["children"][0]["content"]["terminal"],
            "t7"
        );
        core.reply(&write_app["id"], json!({"version":1})).await;
    });

    store
        .submit(request(Action::Create(Box::new(Creation {
            params: hc_proto::terminal::RunParams {
                on: Some("host-a".into()),
                labels: BTreeMap::from([
                    ("herdr.space".into(), "fresh1".into()),
                    ("herdr.tab".into(), "fresht".into()),
                ]),
                ..Default::default()
            },
            edit: Edit {
                tab: tab_key.clone(),
                space: space_key,
                fallback: crate::structure::Tree::pane("pending"),
                incarnations: BTreeMap::new(),
                change: Change::NewTab {
                    terminal: String::new(),
                    name: String::new(),
                },
            },
            promotion: None,
            space_adoption: Some(crate::structure::Adoption {
                machine: Some("host-a".into()),
                space: "fresh1".into(),
                tabs: BTreeMap::from([(tab_key, "fresht".into())]),
                name: "acme-shop".into(),
                ..Default::default()
            }),
            report_created: false,
            register_herdr_app: true,
            only_if_empty: None,
            order: vec![],
        }))))
        .unwrap();

    let written = tokio::time::timeout(testcore::DEADLINE, store.results.recv())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .unwrap_written();
    assert!(written.herdr_app_warning.is_none());
    assert_eq!(written.document.focus.as_deref(), Some("host-a/t7"));
    server.await.unwrap();
}

#[tokio::test]
async fn herdr_app_failure_leaves_created_terminal_and_hc_tui_layout_intact() {
    let (mut store, mut core) = store();
    let space_key = "0:/space:3:sp1";
    let tab_key = "0:/space:3:sp1/tab:3:tb1";
    let server = tokio::spawn(async move {
        hello(&mut core, &["doc.get", "doc.set", "terminal.run"]).await;
        for _ in 0..2 {
            let r = next(&mut core, "doc.get").await;
            core.reply(&r["id"], json!({"version":1,"value":{"schema":1}}))
                .await;
        }
        let run = next(&mut core, "terminal.run").await;
        let mut terminal = testcore::minimal_terminal();
        terminal["address"] = json!("t7");
        terminal["cwd"] = json!("/home/user/acme-shop");
        terminal["labels"] = json!({"herdr.space":"sp1","herdr.tab":"tb1","herdr.seen":"0"});
        core.reply(&run["id"], terminal).await;
        let r3 = next(&mut core, "doc.get").await;
        core.reply(&r3["id"], json!({"version":1,"value":{"schema":1}}))
            .await;
        let w = next(&mut core, "doc.set").await;
        core.reply(&w["id"], json!({"version":2})).await;

        // Target space missing in herdr-app -> fails closed without writing or re-running.
        let read_app = core.read_request().await;
        assert_eq!(read_app["method"], "doc.get");
        assert_eq!(read_app["params"]["name"], "herdr-app");
        core.reply(&read_app["id"], json!({"version":5,"value":{"spaces":[]}}))
            .await;
    });

    store
        .submit(request(Action::Create(Box::new(Creation {
            params: hc_proto::terminal::RunParams {
                labels: BTreeMap::from([
                    ("herdr.space".into(), "sp1".into()),
                    ("herdr.tab".into(), "tb1".into()),
                ]),
                ..Default::default()
            },
            edit: Edit {
                tab: tab_key.into(),
                space: space_key.into(),
                fallback: crate::structure::Tree::pane("pending"),
                incarnations: BTreeMap::new(),
                change: Change::NewTab {
                    terminal: String::new(),
                    name: String::new(),
                },
            },
            promotion: None,
            space_adoption: None,
            report_created: false,
            register_herdr_app: true,
            only_if_empty: None,
            order: vec![],
        }))))
        .unwrap();

    let written = tokio::time::timeout(testcore::DEADLINE, store.results.recv())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .unwrap_written();
    assert!(written.herdr_app_warning.is_some());
    assert_eq!(written.document.focus.as_deref(), Some("t7"));
    server.await.unwrap();
}
