use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use unicode_width::UnicodeWidthStr;

use crate::config::{AgentPanelSortConfig, SidebarCollapsedModeConfig, StatusIndicatorStyle};

use super::ClientShellConfig;
use super::agent_folds::AgentFolds;
use super::render::{ShellHitMap, UpdateBadge};
use super::sidebar_rail::render_rail;
use super::sidebar_rail_tests::{
    agent, ep, render_single, rich_snapshot, test_config, with_render_state,
};
use super::snapshot::{ClientEndpointId, ClientEndpointStatus};
use super::status::{AgentStatus, status_icon};

#[test]
fn boundary_widths_and_heights_preserve_toggle_and_update_badge_fallback() {
    let snap = rich_snapshot();
    let cfg = test_config(SidebarCollapsedModeConfig::Rail);
    let ep_c = HashSet::new();

    for (badge, badge_color) in [
        (UpdateBadge::Update("1.2.3"), cfg.palette.accent),
        (UpdateBadge::Restart("1.2.4"), cfg.palette.green),
    ] {
        for width in 1u16..=5 {
            for height in 1u16..=10 {
                let area = Rect::new(0, 0, width, height);
                let mut buffer = Buffer::empty(area);
                let mut hits = ShellHitMap::default();
                let mut ws_s = 0;
                with_render_state(
                    &[],
                    &ep_c,
                    AgentFolds::empty(),
                    &mut ws_s,
                    badge,
                    |mut s| {
                        render_rail(&mut buffer, area, &snap, &cfg, &mut s, &mut hits);
                    },
                );
                for y in 0..height {
                    assert_eq!(buffer[(width - 1, y)].symbol(), "│");
                }
                if width >= 2 {
                    assert_eq!(hits.sidebar_toggle, Rect::new(0, 0, width - 1, 1));
                    let cx = ((width - 1).min(4)) / 2;
                    assert_eq!(buffer[(cx, 0)].symbol(), "»");
                    if height < 3 {
                        assert_eq!(buffer[(cx, 0)].fg, badge_color);
                    } else {
                        assert_eq!(buffer[(cx, 0)].fg, cfg.palette.overlay0);
                        assert_eq!(buffer[(cx, height - 1)].symbol(), "≡");
                        assert_eq!(buffer[(cx, height - 1)].fg, badge_color);
                    }
                } else {
                    assert_eq!(hits.sidebar_toggle, Rect::default());
                }
            }
        }
    }
}

#[test]
fn multi_endpoint_labels_clip_before_col3_status_and_mouse_capture_off_hides_hits() {
    let snap = rich_snapshot();
    let cfg = test_config(SidebarCollapsedModeConfig::Rail);
    let mut endpoints = vec![ep(
        ClientEndpointId::Local,
        "local",
        ClientEndpointStatus::Online,
        None,
    )];
    let mut collapsed_eps: HashSet<ClientEndpointId> = (1..=101)
        .map(|i| {
            let id = ClientEndpointId::Remote(format!("host-{i}"));
            let st = if i == 100 {
                ClientEndpointStatus::Reconnecting
            } else {
                ClientEndpointStatus::Online
            };
            endpoints.push(ep(id.clone(), &format!("host-{i}"), st, None));
            id
        })
        .collect();
    collapsed_eps.insert(ClientEndpointId::Local);

    let area = Rect::new(0, 0, 5, 110);
    let mut buffer = Buffer::empty(area);
    let mut hits = ShellHitMap::default();
    let mut ws_s = 92;
    with_render_state(
        &endpoints,
        &collapsed_eps,
        AgentFolds::empty(),
        &mut ws_s,
        UpdateBadge::None,
        |mut s| {
            render_rail(&mut buffer, area, &snap, &cfg, &mut s, &mut hits);
        },
    );
    let hit_100 = hits
        .machines
        .iter()
        .find(|m| m.endpoint_id == ClientEndpointId::Remote("host-100".into()))
        .expect("100th remote machine visible after scroll");
    assert!(!hit_100.status_badge.is_empty());
    assert_eq!(hit_100.status_badge.x, 3);
    assert_eq!(hit_100.collapse_toggle, Rect::new(0, hit_100.rect.y, 1, 1));
    assert_ne!(buffer[(3, hit_100.rect.y)].symbol(), "1");
    assert_eq!(buffer[(1, hit_100.rect.y)].symbol(), "1");
    assert_eq!(buffer[(2, hit_100.rect.y)].symbol(), "0");

    let mut no_mouse = cfg;
    no_mouse.mouse_capture = false;
    let (_, hits_off, _) = render_single(32, 24, &no_mouse, &snap, UpdateBadge::None);
    assert_eq!(hits_off.sidebar_toggle, Rect::new(0, 0, 4, 1));
    assert!(hits_off.global_launcher.is_empty());
    assert!(hits_off.extra.sidebar_search.is_none());
    assert!(hits_off.new_workspace.is_empty());
    assert!(hits_off.workspace_body.is_empty());
    assert!(hits_off.agent_body.is_empty());
    assert!(hits_off.workspaces.is_empty());
    assert!(hits_off.agents.is_empty());
    assert!(hits_off.extra.agent_space_headers.is_empty());
    assert!(hits_off.extra.agent_pinned_header.is_none());
    assert!(hits_off.extra.agent_idle_header.is_none());
    assert!(hits_off.extra.agent_helper_summaries.is_empty());

    let multi_eps = vec![
        ep(
            ClientEndpointId::Local,
            "local",
            ClientEndpointStatus::Online,
            Some(&snap),
        ),
        ep(
            ClientEndpointId::Remote("host-a".into()),
            "host-a",
            ClientEndpointStatus::Online,
            Some(&snap),
        ),
    ];
    let mut multi_buf = Buffer::empty(Rect::new(0, 0, 5, 24));
    let mut multi_hits = ShellHitMap::default();
    let mut multi_ws_s = 0;
    let collapsed_agent_spaces = HashSet::from(["docs-site".to_owned()]);
    let remote_agent_spaces = HashMap::from([(
        ClientEndpointId::Remote("host-a".into()),
        collapsed_agent_spaces.clone(),
    )]);
    let mut folds = AgentFolds::empty();
    folds.local = &collapsed_agent_spaces;
    folds.remote = &remote_agent_spaces;
    with_render_state(
        &multi_eps,
        &HashSet::new(),
        folds,
        &mut multi_ws_s,
        UpdateBadge::None,
        |mut s| {
            render_rail(
                &mut multi_buf,
                Rect::new(0, 0, 5, 24),
                &snap,
                &no_mouse,
                &mut s,
                &mut multi_hits,
            );
        },
    );
    assert_eq!(multi_hits.sidebar_toggle, Rect::new(0, 0, 4, 1));
    assert!(multi_hits.global_launcher.is_empty());
    assert!(multi_hits.extra.sidebar_search.is_none());
    assert!(multi_hits.new_workspace.is_empty());
    assert!(multi_hits.workspace_body.is_empty());
    assert!(multi_hits.agent_body.is_empty());
    assert!(multi_hits.machines.is_empty());
    assert!(multi_hits.workspaces.is_empty());
    assert!(multi_hits.endpoint_agents.is_empty());
    assert!(multi_hits.extra.endpoint_agent_space_headers.is_empty());
}

#[test]
fn idle_group_header_fits_within_four_columns_across_indicator_styles() {
    for style in [StatusIndicatorStyle::Dots, StatusIndicatorStyle::Symbols] {
        for count in [1usize, 9, 10] {
            let mut raw = crate::config::Config::default();
            raw.ui.sidebar_collapsed_mode = SidebarCollapsedModeConfig::Rail;
            raw.ui.mobile_width_threshold = 4;
            raw.ui.agent_panel_sort = AgentPanelSortConfig::Spaces;
            raw.ui.fold_idle_agents = true;
            raw.ui.status_indicators = style;
            let cfg = ClientShellConfig::from_config(&raw, None, None, PathBuf::new());

            let mut snap = rich_snapshot();
            snap.workspaces.truncate(1);
            snap.agents = (0..count)
                .map(|i| {
                    agent(
                        &format!("idle-{i}"),
                        "ws-acme",
                        AgentStatus::Idle,
                        false,
                        None,
                    )
                })
                .collect();
            let mut ws_s = 0;
            let mut buffer = Buffer::empty(Rect::new(0, 0, 5, 24));
            let mut hits = ShellHitMap::default();
            with_render_state(
                &[],
                &HashSet::new(),
                AgentFolds::empty(),
                &mut ws_s,
                UpdateBadge::None,
                |mut s| {
                    render_rail(
                        &mut buffer,
                        Rect::new(0, 0, 5, 24),
                        &snap,
                        &cfg,
                        &mut s,
                        &mut hits,
                    )
                },
            );
            let hdr = hits.extra.agent_idle_header.expect("idle header visible");
            assert_eq!(hdr.width, 4);
            assert_eq!(buffer[(4, hdr.y)].symbol(), "│");
            assert_eq!(buffer[(0, hdr.y)].symbol(), "▸");
            assert_eq!(
                buffer[(1, hdr.y)].symbol(),
                status_icon(AgentStatus::Idle, style)
            );
            let row: String = (0..4).map(|x| buffer[(x, hdr.y)].symbol()).collect();
            let used_width = row.trim_end().width();
            assert!(used_width <= 4, "idle header {row:?} exceeded 4 cols");
        }
    }
}

#[test]
fn stale_collapsed_space_chevron_dims_and_short_rail_clears_reveal() {
    let snap = rich_snapshot();
    let cfg = test_config(SidebarCollapsedModeConfig::Rail);
    let host_a = ClientEndpointId::Remote("host-a".into());
    let endpoints = [
        ep(
            ClientEndpointId::Local,
            "local",
            ClientEndpointStatus::Online,
            None,
        ),
        ep(
            host_a.clone(),
            "host-a",
            ClientEndpointStatus::Attention,
            Some(&snap),
        ),
    ];
    let local_empty = HashSet::new();
    let remote_spaces = HashMap::from([(host_a.clone(), HashSet::from(["core-api".to_owned()]))]);
    let mut folds = AgentFolds::empty();
    folds.local = &local_empty;
    folds.remote = &remote_spaces;

    let mut buffer = Buffer::empty(Rect::new(0, 0, 5, 30));
    let mut hits = ShellHitMap::default();
    let mut ws_s = 0;
    with_render_state(
        &endpoints,
        &HashSet::new(),
        folds,
        &mut ws_s,
        UpdateBadge::None,
        |mut s| {
            render_rail(
                &mut buffer,
                Rect::new(0, 0, 5, 30),
                &snap,
                &cfg,
                &mut s,
                &mut hits,
            )
        },
    );
    let hdr = hits
        .extra
        .endpoint_agent_space_headers
        .iter()
        .find(|(_, ep_id, id)| *ep_id == host_a && id == "core-api")
        .expect("stale collapsed space header visible")
        .0;
    assert_eq!(buffer[(0, hdr.y)].symbol(), "▸");
    assert_eq!(buffer[(0, hdr.y)].fg, cfg.palette.overlay0);
    assert!(buffer[(0, hdr.y)].modifier.contains(Modifier::DIM));

    for height in [7u16, 9] {
        let mut short_buf = Buffer::empty(Rect::new(0, 0, 5, height));
        let mut short_hits = ShellHitMap::default();
        let mut short_ws_s = 0;
        let mut revealed_after = true;
        with_render_state(
            &[],
            &HashSet::new(),
            AgentFolds::empty(),
            &mut short_ws_s,
            UpdateBadge::None,
            |mut s| {
                *s.reveal_focused_agent = true;
                render_rail(
                    &mut short_buf,
                    Rect::new(0, 0, 5, height),
                    &snap,
                    &cfg,
                    &mut s,
                    &mut short_hits,
                );
                revealed_after = *s.reveal_focused_agent;
            },
        );
        assert!(
            !revealed_after,
            "reveal_focused_agent must clear at height {height}"
        );
    }
}
