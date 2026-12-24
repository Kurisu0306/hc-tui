use super::*;
use crate::test_support::TestDir;
use std::ffi::OsString;

fn env_with(vars: &[(&str, &str)]) -> Env {
    vars.iter()
        .map(|(key, value)| (OsString::from(key), OsString::from(value)))
        .collect()
}

#[test]
fn endpoint_paths_are_stable_and_distinct() {
    let env = env_with(&[("XDG_STATE_HOME", "/state")]);
    let first = path_for_local_endpoint(&env, Path::new("/run/hc/one.sock")).unwrap();
    let again = path_for_local_endpoint(&env, Path::new("/run/hc/one.sock")).unwrap();
    let second = path_for_local_endpoint(&env, Path::new("/run/hc/two.sock")).unwrap();
    assert_eq!(first, again);
    assert_ne!(first, second);
    assert_eq!(
        first.parent().unwrap(),
        Path::new("/state/hc-tui/client-shell")
    );
}

#[test]
fn remote_preferences_distinguish_targets_sessions_and_component_boundaries() {
    let env = env_with(&[("XDG_STATE_HOME", "/state")]);
    let original = path_for_remote_endpoint(&env, "dev@host-a", "agents").unwrap();
    assert_eq!(
        original,
        path_for_remote_endpoint(&env, "dev@host-a", "agents").unwrap()
    );
    assert_ne!(
        original,
        path_for_remote_endpoint(&env, "other@host-a", "agents").unwrap()
    );
    assert_ne!(
        original,
        path_for_remote_endpoint(&env, "dev@host-a", "other").unwrap()
    );
    assert_ne!(
        path_for_remote_endpoint(&env, "ab", "c").unwrap(),
        path_for_remote_endpoint(&env, "a", "bc").unwrap()
    );
    assert_ne!(
        original,
        path_for_local_endpoint(&env, Path::new("dev@host-a/agents")).unwrap()
    );
}

#[test]
fn state_root_prefers_xdg_then_home() {
    assert_eq!(
        path_for_local_endpoint(
            &env_with(&[("XDG_STATE_HOME", "/state"), ("HOME", "/home")]),
            Path::new("/s.sock")
        )
        .unwrap()
        .parent()
        .unwrap(),
        Path::new("/state/hc-tui/client-shell")
    );
    assert_eq!(
        path_for_local_endpoint(&env_with(&[("HOME", "/home")]), Path::new("/s.sock"))
            .unwrap()
            .parent()
            .unwrap(),
        Path::new("/home/.local/state/hc-tui/client-shell")
    );
    assert!(path_for_local_endpoint(&env_with(&[]), Path::new("/s.sock")).is_none());
}

#[test]
fn legacy_preferences_default_remote_collapses() {
    let preferences: ClientChromePreferences =
        serde_json::from_str(r#"{"collapsed_groups":["/repo"]}"#)
            .expect("legacy client chrome preferences");

    assert_eq!(preferences.collapsed_groups, ["/repo"]);
    assert!(preferences.remote_collapsed_groups.is_empty());
    assert!(preferences.expanded_agent_helpers.is_empty());
    assert!(preferences.remote_expanded_agent_helpers.is_empty());
    assert_eq!(preferences.agent_idle_group_expanded, None);
    assert!(preferences.pinned_agents.is_empty());
    assert!(preferences.remote_pinned_agents.is_empty());
    assert_eq!(preferences.agent_pinned_group_expanded, None);
    assert!(!preferences.local_endpoint_collapsed);
    assert!(preferences.collapsed_endpoints.is_empty());
}

#[test]
fn the_fold_lists_round_trip_through_the_file_beside_the_other_fields() {
    let dir = TestDir::new("hctui-prefs-folds");
    let path = dir.join("prefs.json");
    let saved = ClientChromePreferences {
        sidebar_width: Some(30),
        collapsed_groups: vec!["/repo".into()],
        collapsed_agent_spaces: vec!["space:1:S".into()],
        remote_collapsed_agent_spaces: vec![ClientRemoteCollapsedGroups {
            profile_id: "host-a".into(),
            collapsed_groups: vec!["space:1:U".into()],
        }],
        expanded_agent_helpers: vec!["pane-p1".into()],
        remote_expanded_agent_helpers: vec![ClientRemoteCollapsedGroups {
            profile_id: "host-b".into(),
            collapsed_groups: vec!["pane-r1".into()],
        }],
        agent_idle_group_expanded: Some(true),
        pinned_agents: vec!["pane-pin-1".into()],
        remote_pinned_agents: vec![ClientRemoteCollapsedGroups {
            profile_id: "host-a".into(),
            collapsed_groups: vec!["host-a/p2".into()],
        }],
        agent_pinned_group_expanded: Some(false),
        local_endpoint_collapsed: true,
        collapsed_endpoints: vec!["host-a".into(), "host-b".into()],
        ..ClientChromePreferences::default()
    };
    store(&path, &saved).expect("store");
    let loaded = load(&path).expect("load");
    assert_eq!(loaded.collapsed_agent_spaces, ["space:1:S"]);
    assert_eq!(loaded.remote_collapsed_agent_spaces.len(), 1);
    assert_eq!(loaded.remote_collapsed_agent_spaces[0].profile_id, "host-a");
    assert_eq!(
        loaded.remote_collapsed_agent_spaces[0].collapsed_groups,
        ["space:1:U"]
    );
    assert_eq!(loaded.expanded_agent_helpers, ["pane-p1"]);
    assert_eq!(loaded.remote_expanded_agent_helpers.len(), 1);
    assert_eq!(loaded.remote_expanded_agent_helpers[0].profile_id, "host-b");
    assert_eq!(
        loaded.remote_expanded_agent_helpers[0].collapsed_groups,
        ["pane-r1"]
    );
    assert_eq!(loaded.agent_idle_group_expanded, Some(true));
    assert_eq!(loaded.pinned_agents, ["pane-pin-1"]);
    assert_eq!(loaded.remote_pinned_agents.len(), 1);
    assert_eq!(loaded.remote_pinned_agents[0].profile_id, "host-a");
    assert_eq!(
        loaded.remote_pinned_agents[0].collapsed_groups,
        ["host-a/p2"]
    );
    assert_eq!(loaded.agent_pinned_group_expanded, Some(false));
    assert!(loaded.local_endpoint_collapsed);
    assert_eq!(loaded.collapsed_endpoints, ["host-a", "host-b"]);
    assert_eq!(loaded.sidebar_width, Some(30));
    assert_eq!(loaded.collapsed_groups, ["/repo"]);
    // The key a hand-written or older file uses is the field's name.
    let by_hand: ClientChromePreferences =
        serde_json::from_str(r#"{"collapsed_agent_spaces":["S"]}"#).unwrap();
    assert_eq!(by_hand.collapsed_agent_spaces, ["S"]);
}

#[test]
fn a_file_without_the_fold_fields_loads_with_no_folds() {
    let loaded: ClientChromePreferences = serde_json::from_str(
        r#"{"sidebar_width":28,"agent_panel_sort":"spaces","collapsed_groups":["/repo"]}"#,
    )
    .expect("an older file");
    assert!(loaded.collapsed_agent_spaces.is_empty());
    assert!(loaded.remote_collapsed_agent_spaces.is_empty());
    assert!(loaded.expanded_agent_helpers.is_empty());
    assert!(loaded.remote_expanded_agent_helpers.is_empty());
    assert_eq!(loaded.agent_idle_group_expanded, None);
    assert_eq!(loaded.sidebar_width, Some(28));
    assert_eq!(loaded.collapsed_groups, ["/repo"]);
    assert!(loaded.agent_panel_sort.is_some());
    let written = serde_json::to_string(&loaded).unwrap();
    assert!(
        !written.contains("agent_spaces"),
        "empty folds are not written"
    );
    assert!(
        !written.contains("expanded_agent_helpers"),
        "empty helper expansions are not written"
    );
    assert!(
        !written.contains("agent_idle_group_expanded"),
        "unset idle toggle is not written"
    );
    assert!(
        !written.contains("pinned_agents"),
        "empty pinned agents are not written"
    );
    assert!(
        !written.contains("agent_pinned_group_expanded"),
        "unset pinned toggle is not written"
    );
}

#[test]
fn malformed_and_missing_files_load_as_none() {
    let dir = TestDir::new("hctui-prefs-load");
    let path = dir.join("malformed.json");
    std::fs::write(&path, "not json {").unwrap();
    assert!(load(&path).is_none());
    assert!(load(&dir.join("missing.json")).is_none());
}

#[test]
fn repeated_store_replaces_existing_preferences() {
    let dir = TestDir::new("hctui-prefs-store");
    let path = dir.join("prefs.json");
    store(
        &path,
        &ClientChromePreferences {
            sidebar_width: Some(24),
            ..ClientChromePreferences::default()
        },
    )
    .expect("first preference store");
    store(
        &path,
        &ClientChromePreferences {
            sidebar_width: Some(32),
            ..ClientChromePreferences::default()
        },
    )
    .expect("replacement preference store");
    assert_eq!(load(&path).and_then(|saved| saved.sidebar_width), Some(32));
}

#[test]
fn concurrent_stores_leave_complete_preferences() {
    let dir = TestDir::new("hctui-prefs-concurrent");
    let path = dir.join("prefs.json");
    let writers = (20..28)
        .map(|width| {
            let path = path.clone();
            std::thread::spawn(move || {
                store(
                    &path,
                    &ClientChromePreferences {
                        sidebar_width: Some(width),
                        ..ClientChromePreferences::default()
                    },
                )
            })
        })
        .collect::<Vec<_>>();
    for writer in writers {
        writer.join().expect("preference writer").expect("store");
    }
    assert!(
        load(&path)
            .and_then(|saved| saved.sidebar_width)
            .is_some_and(|width| (20..28).contains(&width))
    );
}
