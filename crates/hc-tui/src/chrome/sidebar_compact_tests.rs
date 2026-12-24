use std::collections::HashMap;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;

use super::*;
use crate::chrome::snapshot::{ClientEndpointStatus, ClientShellAgent, ClientShellWorkspace};
use crate::chrome::status::AgentStatus;

fn dummy_workspace(id: &str) -> ClientShellWorkspace {
    ClientShellWorkspace {
        workspace_id: id.into(),
        active_tab_id: "tab-1".into(),
        new_workspace_cwd: String::new(),
        number: 1,
        label: id.into(),
        folder_name: None,
        custom_label: false,
        branch: None,
        git_ahead_behind: None,
        tokens: Vec::new(),
        checkout: None,
        worktree: None,
        focused: false,
        agent_status: AgentStatus::Idle,
    }
}

fn dummy_agent(pane_id: &str, workspace_id: &str, status: AgentStatus) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: workspace_id.into(),
        tab_id: "tab-1".into(),
        name: None,
        parent: None,
        display_agent: None,
        agent: None,
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        status_msg: None,
        agent_status: status,
        reason: None,
        status_ms: None,
        state_change_seq: 0,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
        worker_popup: false,
    }
}

fn empty_snapshot() -> ClientShellSnapshot {
    ClientShellSnapshot {
        boot_id: "boot-1".into(),
        revision: 1,
        focused_workspace_id: None,
        focused_tab_id: None,
        focused_pane_id: None,
        tab_bar_right: Vec::new(),
        tab_bar_right_separator: String::new(),
        agent_order: Vec::new(),
        agent_view_label: None,
        workspaces: Vec::new(),
        tabs: Vec::new(),
        panes: Vec::new(),
        agents: Vec::new(),
        commands: Vec::new(),
    }
}

#[test]
fn geometry_handles_tiny_heights_and_partitions_without_overlap() {
    for height in 0..=6 {
        for search_bar in [false, true] {
            let geom = compact_sidebar_geometry(Rect::new(0, 0, 24, height), search_bar, 0.5);
            if height == 0 {
                assert_eq!(geom.divider, Rect::default());
                assert!(geom.top_bar.is_none());
                assert!(geom.footer.is_none());
                assert_eq!(geom.workspace_area, Rect::default());
                assert_eq!(geom.detail_area, Rect::default());
                continue;
            }
            assert_eq!(geom.divider, Rect::new(23, 0, 1, height));
            let footer = geom.footer.expect("non-empty height reserves footer row");
            assert_eq!(footer, Rect::new(0, height - 1, 23, 1));
            if search_bar && height > 1 {
                assert_eq!(geom.top_bar, Some(Rect::new(0, 0, 23, 1)));
            } else {
                assert_eq!(geom.top_bar, None);
            }
            let covered_rows = u16::from(geom.top_bar.is_some())
                + geom.workspace_area.height
                + geom.detail_area.height
                + footer.height;
            assert_eq!(covered_rows, height);
            assert!(geom.workspace_area.bottom() <= footer.y);
            if !geom.detail_area.is_empty() && !geom.workspace_area.is_empty() {
                assert_eq!(geom.workspace_area.bottom(), geom.detail_area.y);
            }
        }
    }

    let tall = compact_sidebar_geometry(Rect::new(0, 0, 24, 30), true, 0.5);
    assert_eq!(tall.top_bar, Some(Rect::new(0, 0, 23, 1)));
    assert_eq!(tall.footer, Some(Rect::new(0, 29, 23, 1)));
    assert_eq!(
        tall.workspace_area.height + tall.detail_area.height,
        28,
        "middle 28 rows split cleanly between spaces and agents"
    );
    assert_eq!(
        tall.section_divider,
        Rect::new(0, tall.workspace_area.bottom(), 23, 1)
    );
}

#[test]
fn section_ratio_mapping_excludes_compact_chrome_rows() {
    assert_eq!(sidebar_section_ratio_from_row((0, 0), true, true, 5), None);
    assert_eq!(sidebar_section_ratio_from_row((0, 1), true, false, 0), None);
    assert_eq!(sidebar_section_ratio_from_row((0, 2), true, true, 0), None);
    assert_eq!(
        sidebar_section_ratio_from_row((0, 0), false, false, 0),
        None
    );
    // Baseline span is full 0..30: row 15 => 0.5.
    let base = sidebar_section_ratio_from_row((0, 30), false, false, 15).unwrap();
    assert!((base - 0.5).abs() < 1e-4);

    // Compact with search bar on 30-row divider: top_bar takes row 0, footer takes row 29,
    // leaving 28 rows starting at row 1. Row 15 maps to 14 / 28 = 0.5.
    let compact_search = sidebar_section_ratio_from_row((0, 30), true, true, 15).unwrap();
    assert!((compact_search - 0.5).abs() < 1e-4);

    // Compact without search bar: top_bar absent, footer takes row 29 => 29 rows from row 0.
    let compact_plain = sidebar_section_ratio_from_row((0, 30), true, false, 15).unwrap();
    assert!((compact_plain - (15.0 / 29.0)).abs() < 1e-4);

    assert_eq!(
        sidebar_section_ratio_from_row((0, 30), true, true, 0),
        Some(0.1)
    );
    assert_eq!(
        sidebar_section_ratio_from_row((0, 30), true, true, 29),
        Some(0.9)
    );
}

#[test]
fn format_elapsed_age_covers_boundaries_and_missing_context() {
    let t0 = Instant::now();
    assert_eq!(format_elapsed_age(t0, t0).as_deref(), Some("<1m"));
    assert_eq!(
        format_elapsed_age(t0, t0 + Duration::from_secs(59)).as_deref(),
        Some("<1m")
    );
    assert_eq!(
        format_elapsed_age(t0, t0 + Duration::from_secs(60)).as_deref(),
        Some("1m")
    );
    assert_eq!(
        format_elapsed_age(t0, t0 + Duration::from_secs(3599)).as_deref(),
        Some("59m")
    );
    assert_eq!(
        format_elapsed_age(t0, t0 + Duration::from_secs(3600)).as_deref(),
        Some("1h")
    );
    assert_eq!(
        format_elapsed_age(t0, t0 + Duration::from_secs(86_399)).as_deref(),
        Some("23h")
    );
    assert_eq!(
        format_elapsed_age(t0, t0 + Duration::from_secs(86_400)).as_deref(),
        Some("1d")
    );
    assert_eq!(format_elapsed_age(t0 + Duration::from_secs(1), t0), None);

    let mut since = HashMap::new();
    since.insert((ClientEndpointId::Local, "t1".into()), t0);
    let ctx = CompactRenderContext {
        status_since: Some(&since),
        now: Some(t0 + Duration::from_secs(300)),
    };
    assert_eq!(
        agent_elapsed_age(ctx, &ClientEndpointId::Local, "t1").as_deref(),
        Some("5m")
    );
    assert_eq!(agent_elapsed_age(ctx, &ClientEndpointId::Local, "t2"), None);
    let reversed_ctx = CompactRenderContext {
        status_since: Some(&since),
        now: t0.checked_sub(Duration::from_secs(1)),
    };
    if reversed_ctx.now.is_some() {
        assert_eq!(
            agent_elapsed_age(reversed_ctx, &ClientEndpointId::Local, "t1"),
            None
        );
    }
    let mut future_since = HashMap::new();
    future_since.insert(
        (ClientEndpointId::Local, "t1".into()),
        t0 + Duration::from_secs(5),
    );
    assert_eq!(
        agent_elapsed_age(
            CompactRenderContext {
                status_since: Some(&future_since),
                now: Some(t0),
            },
            &ClientEndpointId::Local,
            "t1"
        ),
        None
    );
    assert_eq!(
        agent_elapsed_age(
            CompactRenderContext::empty(),
            &ClientEndpointId::Local,
            "t1"
        ),
        None
    );
}

#[test]
fn helper_toggle_rect_places_chevron_two_left_of_dot_or_omits_when_narrow() {
    assert_eq!(compact_helper_toggle_rect(Rect::new(0, 2, 3, 1), 1), None);
    assert_eq!(
        compact_helper_toggle_rect(Rect::new(0, 2, 4, 1), 1),
        Some(Rect::new(1, 2, 1, 1))
    );
    assert_eq!(compact_helper_toggle_rect(Rect::new(0, 2, 4, 1), 2), None);
    assert_eq!(
        compact_helper_toggle_rect(Rect::new(0, 2, 23, 1), 1),
        Some(Rect::new(20, 2, 1, 1))
    );
}

#[test]
fn snapshot_and_endpoint_agent_counts_include_all_rendered_scope_agents() {
    let mut snap = empty_snapshot();
    snap.workspaces = vec![dummy_workspace("w1")];
    snap.agents = vec![
        dummy_agent("p1", "w1", AgentStatus::Working),
        dummy_agent("p2", "w1", AgentStatus::Blocked),
        dummy_agent("p3", "w1", AgentStatus::Idle),
        dummy_agent("p4", "w1", AgentStatus::Error),
        dummy_agent("orphan", "missing-ws", AgentStatus::Blocked),
    ];
    snap.agent_order = vec![
        "p1".into(),
        "p2".into(),
        "p3".into(),
        "p4".into(),
        "orphan".into(),
    ];
    assert_eq!(compact_snapshot_agent_counts(&snap), (4, 2));

    let endpoints = vec![
        ClientShellEndpoint {
            endpoint_id: ClientEndpointId::Local,
            label: "Local".into(),
            status: ClientEndpointStatus::Online,
            detail: None,
            snapshot: Some(Box::new(snap)),
            snapshot_generation: Some(1),
            agent_recency: HashMap::new(),
        },
        ClientShellEndpoint {
            endpoint_id: ClientEndpointId::Remote("host-a".into()),
            label: "host-a".into(),
            status: ClientEndpointStatus::Online,
            detail: None,
            snapshot: Some(Box::new(empty_snapshot())),
            snapshot_generation: Some(1),
            agent_recency: HashMap::new(),
        },
    ];
    assert_eq!(compact_endpoint_agent_counts(&endpoints), (4, 2));
}
