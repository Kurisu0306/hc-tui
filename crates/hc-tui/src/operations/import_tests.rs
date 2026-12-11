use super::import::import_with;
use super::*;
use crate::import_v1::{AgentPlan, PanePlan, Plan, PlanTree, SpacePlan, TabPlan};
use crate::testcore;
use hc_proto::client::Client;
use serde_json::json;

fn pane(cwd: &str, agent: Option<AgentPlan>) -> PanePlan {
    PanePlan {
        cwd: cwd.into(),
        label: None,
        public_id: None,
        agent,
    }
}

#[tokio::test]
async fn an_import_runs_one_kept_shell_per_pane_and_writes_the_layout_once() {
    let plan = Plan {
        active: Some(0),
        spaces: vec![SpacePlan {
            cwd: "/src/acme".into(),
            name: "acme".into(),
            custom_label: false,
            active_tab: 1,
            tabs: vec![
                TabPlan {
                    name: Some("modeling".into()),
                    root: PlanTree::Split {
                        vertical: false,
                        ratio: 0.4,
                        first: Box::new(PlanTree::Pane(0)),
                        second: Box::new(PlanTree::Pane(1)),
                    },
                    panes: vec![
                        pane("/src/acme", None),
                        pane(
                            "/src/acme/web",
                            Some(AgentPlan {
                                agent: "codex".into(),
                                argv: Some(vec!["codex".into(), "resume".into(), "abc".into()]),
                                title: Some("fix the parser".into()),
                                since_ms: 7,
                            }),
                        ),
                    ],
                    focused: Some(1),
                    zoomed: false,
                },
                TabPlan {
                    name: None,
                    root: PlanTree::Pane(0),
                    panes: vec![pane("/src/acme/docs", None)],
                    focused: None,
                    zoomed: false,
                },
            ],
        }],
    };
    let (mut core, read, write) = testcore::pair(65536);
    let server = tokio::spawn(async move {
        tests::hello(&mut core, &["doc.get", "doc.set", "terminal.run"]).await;
        for (index, cwd) in ["/src/acme", "/src/acme/web", "/src/acme/docs"]
            .into_iter()
            .enumerate()
        {
            let run = tests::next(&mut core, "terminal.run").await;
            let params = &run["params"];
            assert_eq!(params["cwd"], cwd);
            assert_eq!(params["keep"], true);
            assert_eq!(params["rm"], true);
            assert_eq!(params["no_parent"], true);
            assert_eq!(params["env"]["HERDR_ENV"], "1");
            assert_eq!(params["labels"]["herdr.space"], "id0");
            assert_eq!(
                params["labels"]["herdr.tab"],
                if index < 2 { "id1" } else { "id2" }
            );
            assert!(
                params["argv"].as_array().is_none_or(|argv| argv.is_empty()),
                "a pane is the machine's shell"
            );
            let note = &params["labels"]["herdr.hibernated"];
            if index == 1 {
                let note: serde_json::Value = serde_json::from_str(note.as_str().unwrap()).unwrap();
                assert_eq!(note["argv"], json!(["codex", "resume", "abc"]));
                assert_eq!(note["title"], "fix the parser");
            } else {
                assert!(note.is_null(), "only an agent pane is hibernated");
            }
            let mut terminal = testcore::minimal_terminal();
            terminal["address"] = json!(format!("t{}", index + 1));
            core.reply(&run["id"], terminal).await;
        }
        let read = tests::next(&mut core, "doc.get").await;
        core.reply(&read["id"], json!({"value": null, "version": 0}))
            .await;
        let write = tests::next(&mut core, "doc.set").await;
        let document = Document::decode(write["params"]["value"].clone()).unwrap();
        let space = "0:/space:3:id0";
        let (first, second) = ("0:/space:3:id0/tab:3:id1", "0:/space:3:id0/tab:3:id2");
        assert_eq!(
            document.tabs[first].root,
            Some(crate::structure::Tree::split(
                crate::structure::Tree::pane("t1"),
                crate::structure::Tree::pane("t2"),
                false,
                0.4
            ))
        );
        assert_eq!(document.tabs[first].name.as_deref(), Some("modeling"));
        assert_eq!(document.tabs[first].focused.as_deref(), Some("t2"));
        assert_eq!(
            document.tabs[second].root.as_ref().unwrap().terminals(),
            ["t3"]
        );
        assert_eq!(
            document.order[space],
            ["space:3:id0/tab:3:id1", "space:3:id0/tab:3:id2"]
        );
        assert_eq!(document.active[space], second);
        let adoption = &document.adoptions[space];
        assert_eq!(
            (adoption.space.as_str(), adoption.name.as_str()),
            ("id0", "acme")
        );
        assert_eq!(adoption.tabs[first], "id1");
        assert_eq!(
            document.focus.as_deref(),
            Some("t3"),
            "the active tab's pane"
        );
        core.reply(&write["id"], json!({"version": 1})).await;
    });
    let client = Client::open(read, write, None).await.unwrap();
    let mut next = 0;
    let imported = import_with(&client, &plan, || {
        next += 1;
        Ok(format!("id{}", next - 1))
    })
    .await
    .unwrap();
    assert_eq!(imported.terminals, ["t1", "t2", "t3"]);
    assert_eq!(
        (imported.spaces, imported.tabs, imported.hibernated),
        (1, 2, 1)
    );
    server.await.unwrap();
}
