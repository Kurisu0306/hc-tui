use std::sync::Arc;

use hc_proto::terminal::{Foreground, RepositoryFacts, Terminal};
use hc_proto::watch::{DocKey, Document, View};
use serde_json::json;

use crate::project::{layout_key, project_with_options};
use crate::sidebar::fixture::{machine, term, view};
use crate::structure::{Adoption, Document as OwnDocument, ReadOptions, is_app_space_id};

const OPAQUE_SPACE: &str = "0123456789abcdef0123456789abcdef";
const OPAQUE_TAB: &str = "fedcba9876543210fedcba9876543210";
const APP_OPAQUE_SPACE: &str = "sp0123456789abcdef0123456789abcdef";
const APP_OPAQUE_TAB: &str = "tb0123456789abcdef0123456789abcdef";

fn foreground(cwd: &str) -> Option<Foreground> {
    Some(Foreground {
        pid: 200,
        name: "zsh".into(),
        argv: vec!["-zsh".into()],
        cwd: cwd.into(),
    })
}

fn tagged_remote_term(address: &str, space: &str, tab: &str, cwd: &str) -> Terminal {
    let mut t = term(address);
    t.cwd = cwd.into();
    t.labels.insert("herdr.space".into(), space.into());
    t.labels.insert("herdr.tab".into(), tab.into());
    t
}

fn attach_doc(v: &mut View, name: &str, machine_name: Option<&str>, value: serde_json::Value) {
    v.documents_mut().insert(
        DocKey {
            machine: machine_name.map(str::to_owned),
            name: name.into(),
        },
        Arc::new(Document {
            value,
            version: 1,
            ..Default::default()
        }),
    );
}

fn project_label(v: &View, selected: &str) -> (String, bool) {
    let projected = project_with_options(v, Some(selected), ReadOptions::default());
    let workspace = &projected.snapshot.workspaces[0];
    (workspace.label.clone(), workspace.custom_label)
}

fn adopted_view(
    t: Terminal,
    machine_name: Option<&str>,
    space_key: &str,
    space_raw: &str,
    name: &str,
    custom_label: bool,
) -> View {
    let machines = machine_name
        .map(|m| vec![machine(m, "connected")])
        .unwrap_or_default();
    let mut v = view(vec![t], machines);
    let mut own = OwnDocument::default();
    own.adoptions.insert(
        layout_key(machine_name, space_key),
        Adoption {
            machine: machine_name.map(str::to_owned),
            space: space_raw.into(),
            name: name.into(),
            custom_label,
            ..Default::default()
        },
    );
    attach_doc(&mut v, "hc-tui", None, serde_json::to_value(own).unwrap());
    v
}

#[test]
fn unadopted_opaque_space_at_root_cwd_displays_slash() {
    let t = tagged_remote_term("host-b/t1", OPAQUE_SPACE, OPAQUE_TAB, "/");
    let v = view(vec![t], vec![machine("host-b", "connected")]);
    assert_eq!(project_label(&v, "host-b/t1"), ("/".to_owned(), false));
}

#[test]
fn unadopted_opaque_space_at_triple_slash_cwd_displays_slash() {
    let t = tagged_remote_term("host-b/t1", OPAQUE_SPACE, OPAQUE_TAB, "///");
    let v = view(vec![t], vec![machine("host-b", "connected")]);
    assert_eq!(project_label(&v, "host-b/t1"), ("/".to_owned(), false));
}

#[test]
fn automatic_adoption_at_root_cwd_displays_slash() {
    let auto_t = tagged_remote_term("host-b/t1", "s1", "tab1", "/");
    let auto_v = adopted_view(
        auto_t,
        Some("host-b"),
        "space:2:s1",
        "s1",
        "acme-shop",
        false,
    );
    assert_eq!(project_label(&auto_v, "host-b/t1"), ("/".to_owned(), false));
}

#[test]
fn non_root_and_trailing_slash_folders_resolve_on_opaque_workspace() {
    for cwd in ["/home/user/acme-shop", "/home/user/acme-shop/"] {
        let t = tagged_remote_term("host-b/t1", OPAQUE_SPACE, OPAQUE_TAB, cwd);
        let v = view(vec![t], vec![machine("host-b", "connected")]);
        assert_eq!(
            project_label(&v, "host-b/t1"),
            ("acme-shop".to_owned(), false),
            "non-root cwd={cwd:?}"
        );
    }
}

#[test]
fn folderless_unadopted_opaque_space_retains_space_name_fallback() {
    let t = tagged_remote_term("host-b/t1", OPAQUE_SPACE, OPAQUE_TAB, "");
    let v = view(vec![t], vec![machine("host-b", "connected")]);
    assert_eq!(
        project_label(&v, "host-b/t1"),
        (OPAQUE_SPACE.to_owned(), false)
    );
}

#[test]
fn stale_automatic_adoption_with_opaque_name_is_ignored_while_custom_survives() {
    let app_doc = json!({
        "spaces": [{
            "id": "s1",
            "name": "",
            "folder": "",
            "tabs": [{"id": "tab1", "root": {"type": "block", "content": {"terminal": "t1"}}}]
        }]
    });

    for (custom_label, expected) in [(false, ""), (true, OPAQUE_SPACE)] {
        let mut t = term("t1");
        t.cwd = String::new();
        let mut v = adopted_view(t, None, "space:2:s1", "s1", OPAQUE_SPACE, custom_label);
        attach_doc(&mut v, "herdr-app", None, app_doc.clone());
        assert_eq!(
            project_label(&v, "t1"),
            (expected.to_owned(), custom_label),
            "custom_label={custom_label}"
        );
    }
}

#[test]
fn foreground_cwd_overrides_static_cwd_and_empty_foreground_falls_back() {
    let mut with_fg = tagged_remote_term(
        "host-b/t1",
        OPAQUE_SPACE,
        OPAQUE_TAB,
        "/home/user/acme-shop",
    );
    with_fg.foreground = foreground("/home/user/core-api");
    let v_fg = view(vec![with_fg], vec![machine("host-b", "connected")]);
    assert_eq!(
        project_label(&v_fg, "host-b/t1"),
        ("core-api".to_owned(), false)
    );

    let mut empty_fg = tagged_remote_term(
        "host-b/t1",
        OPAQUE_SPACE,
        OPAQUE_TAB,
        "/home/user/acme-shop",
    );
    empty_fg.foreground = foreground("");
    let v_fallback = view(vec![empty_fg], vec![machine("host-b", "connected")]);
    assert_eq!(
        project_label(&v_fallback, "host-b/t1"),
        ("acme-shop".to_owned(), false)
    );
}

#[test]
fn facts_auto_label_beats_automatic_adoption_and_opaque_name_when_folderless() {
    let mut t = tagged_remote_term("host-b/t1", OPAQUE_SPACE, OPAQUE_TAB, "");
    t.repository = Some(RepositoryFacts {
        core_id: "id-host-b".into(),
        cwd: String::new(),
        auto_label: Some("core-api".into()),
        checkout: None,
        state: "ready".into(),
        branch: None,
        ahead_behind: None,
    });
    let space_id = format!("space:{}:{OPAQUE_SPACE}", OPAQUE_SPACE.len());
    let v = adopted_view(
        t,
        Some("host-b"),
        &space_id,
        OPAQUE_SPACE,
        "acme-shop",
        false,
    );
    assert_eq!(
        project_label(&v, "host-b/t1"),
        ("core-api".to_owned(), false)
    );
}

#[test]
fn multi_terminal_opaque_space_skips_empty_leading_terminal_for_live_folder() {
    let mut first = tagged_remote_term("host-b/t1", OPAQUE_SPACE, OPAQUE_TAB, "");
    first.created_ms = 1;
    first.foreground = foreground("");
    let mut second = tagged_remote_term(
        "host-b/t2",
        OPAQUE_SPACE,
        OPAQUE_TAB,
        "/home/user/acme-shop",
    );
    second.created_ms = 2;
    second.foreground = foreground("/home/user/core-api");
    let v = view(vec![first, second], vec![machine("host-b", "connected")]);
    assert_eq!(
        project_label(&v, "host-b/t1"),
        ("core-api".to_owned(), false)
    );
}

#[test]
fn app_space_id_rules_and_live_sp_orphan_display_behavior_are_preserved() {
    let app_doc = json!({
        "spaces": [{
            "id": "s1",
            "name": "",
            "folder": "/home/user/acme-shop",
            "tabs": [{"id": "tab1", "root": {"type": "block", "content": {"terminal": "t1"}}}]
        }]
    });
    let valid_ids = [
        APP_OPAQUE_SPACE,
        "sp0123456789ABCDEF0123456789ABCDEF",
        "sp0123456789abcdef0123456789ABCDEF",
    ];
    let invalid_ids = [
        "sp0123456789abcdef0123456789abcde",
        "sp0123456789abcdef0123456789abcdef0",
        OPAQUE_SPACE,
        APP_OPAQUE_TAB,
        "xx0123456789abcdef0123456789abcdef",
        "SP0123456789abcdef0123456789abcdef",
        "sp0123456789abcdef0123456789abcdeg",
        "sp0123456789abcdef0123456789abcde-",
    ];

    for (candidate, should_hide) in valid_ids
        .into_iter()
        .map(|id| (id, true))
        .chain(invalid_ids.into_iter().map(|id| (id, false)))
    {
        assert_eq!(is_app_space_id(candidate), should_hide, "{candidate}");
        let kept = crate::sidebar::fixture::agent("t1", "idle");
        let mut finished = tagged_remote_term("t2", candidate, APP_OPAQUE_TAB, "");
        finished.state = "finished".into();
        finished.reason = Some("killed".into());
        let mut v = view(vec![kept, finished], vec![]);
        attach_doc(&mut v, "herdr-app", None, app_doc.clone());
        let workspaces = project_with_options(&v, Some("t1"), ReadOptions::default())
            .snapshot
            .workspaces;
        assert_eq!(
            workspaces.len(),
            if should_hide { 1 } else { 2 },
            "closed-app-space projection for {candidate}"
        );
    }

    let kept = crate::sidebar::fixture::agent("t1", "idle");
    let orphan = tagged_remote_term(
        "t2",
        APP_OPAQUE_SPACE,
        APP_OPAQUE_TAB,
        "/home/user/acme-shop",
    );
    let mut v = view(vec![kept, orphan], vec![]);
    attach_doc(&mut v, "herdr-app", None, app_doc);
    let projected = project_with_options(&v, Some("t2"), ReadOptions::default());
    let orphan_ws = projected
        .snapshot
        .workspaces
        .iter()
        .find(|w| w.label == APP_OPAQUE_SPACE)
        .expect("live sp<32-hex> orphan workspace");
    assert!(orphan_ws.custom_label);
}
