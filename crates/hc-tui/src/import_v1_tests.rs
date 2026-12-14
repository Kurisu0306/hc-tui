use super::*;
use serde_json::json;

fn session() -> Session {
    serde_json::from_value(json!({
        "version": 3,
        "workspaces": [
            {
                "id": "w2",
                "custom_name": null,
                "identity_cwd": "/src/acme/web",
                "public_pane_numbers": {"5": 25, "6": 31, "7": 46},
                "tabs": [
                    {
                        "custom_name": "modeling",
                        "layout": {"Split": {
                            "direction": "Horizontal", "ratio": 0.4,
                            "first": {"Pane": 5},
                            "second": {"Split": {
                                "direction": "Vertical", "ratio": 7.0,
                                "first": {"Pane": 6}, "second": {"Pane": 7}}}}},
                        "panes": {
                            "5": {"cwd": "/src/acme/web"},
                            "6": {"cwd": "/src/acme",
                                  "agent_session": {"source": "herdr:codex", "agent": "codex", "kind": "id", "value": "0199aaaa-0000-7000-8000-000000000001"},
                                  "agent_state_change": {"state": "Idle", "at_ms": 1700000000123u64}},
                            "7": {"cwd": "/src/acme", "label": "logs"}
                        },
                        "zoomed": false, "focused": 6, "root_pane": 5
                    },
                    {
                        "custom_name": null,
                        "layout": {"Pane": 9},
                        "panes": {"9": {"cwd": "/src/acme",
                                        "agent_resume": {"source": "x", "agent": "pi", "argv": ["pi", "--session", "/s/1.jsonl"]}}},
                        "zoomed": false, "focused": 9, "root_pane": 9
                    }
                ],
                "active_tab": 1
            },
            {"id": "w3", "custom_name": "scratch", "identity_cwd": "/tmp/x", "tabs": [], "active_tab": 0},
            {
                "id": "w4", "custom_name": "notes", "identity_cwd": "/home/u/notes",
                "tabs": [{"custom_name": null, "layout": {"Pane": 1}, "panes": {}, "zoomed": false}],
                "active_tab": 0
            }
        ],
        "active": 2,
        "selected": 2
    }))
    .unwrap()
}

#[test]
fn public_ids_count_in_v1s_bijective_base_32() {
    assert_eq!(public_number(1), "1");
    assert_eq!(public_number(25), "S");
    assert_eq!(public_number(31), "Z");
    assert_eq!(public_number(32), "0");
    assert_eq!(public_number(33), "11");
    assert_eq!(public_number(46), "1E");
}

#[test]
fn a_session_becomes_the_same_spaces_tabs_and_splits() {
    let plan = plan(&session());
    assert_eq!(plan.spaces.len(), 2, "a workspace with no tab is left out");
    assert_eq!(
        plan.active,
        Some(1),
        "the active index follows the kept spaces"
    );

    let acme = &plan.spaces[0];
    assert_eq!((acme.name.as_str(), acme.custom_label), ("web", false));
    assert_eq!(acme.active_tab, 1);
    let tab = &acme.tabs[0];
    assert_eq!(tab.name.as_deref(), Some("modeling"));
    assert_eq!(tab.focused, Some(1));
    assert_eq!(
        tab.root,
        PlanTree::Split {
            vertical: false,
            ratio: 0.4,
            first: Box::new(PlanTree::Pane(0)),
            second: Box::new(PlanTree::Split {
                vertical: true,
                // An out-of-range ratio falls back to an even split.
                ratio: 0.5,
                first: Box::new(PlanTree::Pane(1)),
                second: Box::new(PlanTree::Pane(2)),
            }),
        }
    );
    assert_eq!(tab.panes[0].public_id.as_deref(), Some("w2:pS"));
    assert_eq!(tab.panes[1].public_id.as_deref(), Some("w2:pZ"));
    assert_eq!(tab.panes[2].label.as_deref(), Some("logs"));
    assert_eq!(tab.panes[0].agent, None);

    let codex = tab.panes[1].agent.as_ref().unwrap();
    assert_eq!(
        codex.argv.as_ref().unwrap().join(" "),
        "codex resume 0199aaaa-0000-7000-8000-000000000001"
    );
    assert_eq!(codex.since_ms, 1700000000123);
    let note = codex.hibernation().unwrap();
    assert_eq!(
        (note.agent.as_str(), note.since_ms),
        ("codex", 1700000000123)
    );

    // A resume command the agent reported itself is taken as it is.
    let reported = acme.tabs[1].panes[0].agent.as_ref().unwrap();
    assert_eq!(
        reported.argv.as_ref().unwrap().join(" "),
        "pi --session /s/1.jsonl"
    );

    // A pane the snapshot has no record of opens in the workspace's directory.
    let notes = &plan.spaces[1];
    assert_eq!((notes.name.as_str(), notes.custom_label), ("notes", true));
    assert_eq!(notes.tabs[0].panes[0].cwd, "/home/u/notes");
}

#[test]
fn spaces_without_a_chosen_name_take_their_repositorys() {
    let mut plan = plan(&session());
    plan.name_spaces(|cwd| (cwd == "/src/acme/web").then(|| "acme".to_owned()));
    assert_eq!(plan.spaces[0].name, "acme");
    plan.name_spaces(|_| Some("never".into()));
    assert_eq!(plan.spaces[1].name, "notes", "a chosen name is kept");
}

#[test]
fn the_running_server_supplies_titles_and_agents_the_snapshot_lacks() {
    let mut plan = plan(&session());
    plan.apply_pane_list(&json!({"id": "cli", "result": {"type": "pane_list", "panes": [
        {"pane_id": "w2:pZ", "agent": "codex", "terminal_title": "⠴ fix the parser", "terminal_title_stripped": "fix the parser"},
        {"pane_id": "w2:pS", "agent": "claude", "terminal_title_stripped": "review"},
        {"pane_id": "w2:p1E", "terminal_title_stripped": "user@host:/src"},
        {"pane_id": "w9:p1", "agent": "codex"}
    ]}}));
    let tab = &plan.spaces[0].tabs[0];
    assert_eq!(
        tab.panes[1].agent.as_ref().unwrap().title.as_deref(),
        Some("fix the parser")
    );
    // An agent v1 has no session for is known, but cannot be woken yet.
    let found = tab.panes[0].agent.as_ref().unwrap();
    assert_eq!((found.agent.as_str(), &found.argv), ("claude", &None));
    assert_eq!(found.hibernation(), None);
    assert_eq!(tab.panes[2].agent, None, "a shell stays a shell");
    assert_eq!(plan.counts(), (2, 3, 5, 2, 1));

    plan.discover_sessions(|pane, agent| {
        (pane == "w2:pS" && agent == "claude")
            .then(|| resume("claude", "11111111-2222-4333-8444-555555555555"))
    });
    let woken = plan.spaces[0].tabs[0].panes[0].agent.as_ref().unwrap();
    assert_eq!(
        woken.argv.as_ref().unwrap().join(" "),
        "claude --resume 11111111-2222-4333-8444-555555555555"
    );
    assert_eq!(plan.counts(), (2, 3, 5, 3, 0));
    let text = plan.describe();
    assert!(text.contains("codex — hibernated, wakes with `codex resume 0199aaaa-0000-7000-8000-000000000001` (fix the parser)"), "{text}");
    assert!(
        text.ends_with("2 spaces, 3 tabs, 5 panes; 3 agents hibernated\n"),
        "{text}"
    );
}

fn resume(agent: &str, id: &str) -> Vec<String> {
    crate::hibernate::resume_argv(agent, id).unwrap()
}

fn key(argv: &[String]) -> (String, String) {
    crate::hibernate::session_key(argv).unwrap()
}

#[test]
fn a_second_import_leaves_out_what_the_core_already_has() {
    let codex = resume("codex", "0199aaaa-0000-7000-8000-000000000001");
    let mut first = plan(&session());
    first.name_spaces(|cwd| (cwd == "/src/acme/web").then(|| "acme".to_owned()));

    // Nothing is on the core: everything comes over.
    let mut whole = first.clone();
    assert_eq!(whole.retain_missing(&Present::default()), 0);
    assert_eq!(whole, first);

    // The core shows `acme` and holds the codex session.
    let present = Present {
        sessions: [key(&codex)].into(),
        spaces: [("acme".to_owned(), "raw-acme".to_owned())].into(),
    };
    let mut again = first.clone();
    assert_eq!(again.retain_missing(&present), 1);
    let acme = &again.spaces[0];
    assert!(acme.into_existing);
    // The first tab lost its agent and has only shells left: it came over
    // before. The second still has an agent the core does not hold.
    assert_eq!(acme.tabs.len(), 1);
    assert_eq!(
        acme.tabs[0].panes[0]
            .agent
            .as_ref()
            .unwrap()
            .argv
            .as_ref()
            .unwrap()
            .join(" "),
        "pi --session /s/1.jsonl"
    );
    assert_eq!(acme.active_tab, 0);
    // A space the core does not show comes over whole, shells included.
    let notes = &again.spaces[1];
    assert!(!notes.into_existing);
    assert_eq!(notes.tabs.len(), 1);
    assert_eq!(again.active, Some(1));
    assert!(
        again
            .describe()
            .starts_with("acme (added to the space already here)\n")
    );

    // With every session here and every space shown, nothing is left.
    let all = Present {
        sessions: [key(&codex), ("pi".to_owned(), "/s/1.jsonl".to_owned())].into(),
        spaces: [
            ("acme".to_owned(), "a".to_owned()),
            ("notes".to_owned(), "n".to_owned()),
        ]
        .into(),
    };
    let mut none = first.clone();
    assert_eq!(none.retain_missing(&all), 2);
    assert!(none.spaces.is_empty());
    assert_eq!(none.active, None);
}

#[test]
fn a_pane_dropped_from_a_split_leaves_the_rest_of_the_tab_in_shape() {
    let mut plan = plan(&session());
    plan.apply_pane_list(&json!({"panes": [{"pane_id": "w2:pS", "agent": "claude"}]}));
    plan.discover_sessions(|_, agent| Some(resume(agent, "11111111-2222-4333-8444-555555555555")));
    // Only the codex session in the middle of the three-pane tab is here,
    // and the space is new to the core: the tab keeps its other two panes.
    let present = Present {
        sessions: [key(&resume(
            "codex",
            "0199aaaa-0000-7000-8000-000000000001",
        ))]
        .into(),
        spaces: Default::default(),
    };
    assert_eq!(plan.retain_missing(&present), 1);
    let tab = &plan.spaces[0].tabs[0];
    assert_eq!(tab.panes.len(), 2);
    assert_eq!(tab.panes[1].label.as_deref(), Some("logs"));
    assert_eq!(
        tab.root,
        PlanTree::Split {
            vertical: false,
            ratio: 0.4,
            first: Box::new(PlanTree::Pane(0)),
            second: Box::new(PlanTree::Pane(1)),
        }
    );
    assert_eq!(tab.focused, None, "the focused pane was the one left out");
}

#[test]
fn an_antigravity_pane_is_recognised_and_matched_whatever_flags_it_was_started_with() {
    let mut plan = plan(&session());
    // v1 saves no session for the Antigravity CLI: its pane is known only
    // from the running server, and its session from its process.
    plan.apply_pane_list(&json!({"panes": [{"pane_id": "w2:pS", "agent": "agy", "terminal_title_stripped": "tidy the docs"}]}));
    let id = "11111111-2222-4333-8444-555555555555";
    let started = vec![
        "agy".to_owned(),
        "--model=provider/model".to_owned(),
        "--conversation".to_owned(),
        id.to_owned(),
    ];
    plan.discover_sessions(|pane, agent| {
        (pane == "w2:pS" && agent == "agy").then(|| started.clone())
    });
    let pane = &plan.spaces[0].tabs[0].panes[0];
    let agent = pane.agent.as_ref().unwrap();
    assert_eq!(
        (agent.agent.as_str(), agent.title.as_deref()),
        ("agy", Some("tidy the docs"))
    );
    assert_eq!(
        agent.hibernation().unwrap().line(),
        format!("agy --model=provider/model --conversation {id}")
    );
    // The core holds the same conversation, resumed without the flags:
    // it is the same session, so the pane is left out.
    let present = Present {
        sessions: [key(&resume("agy", id))].into(),
        spaces: Default::default(),
    };
    assert_eq!(plan.retain_missing(&present), 1);
    assert_eq!(plan.spaces[0].tabs[0].panes.len(), 2);
}
