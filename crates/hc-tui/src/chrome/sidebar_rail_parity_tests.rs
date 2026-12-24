use std::collections::HashSet;
use std::path::PathBuf;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::config::SidebarCollapsedModeConfig;

use super::agent_folds::AgentFolds;
use super::render::{ShellHitMap, UpdateBadge, render_shell};
use super::sidebar_rail_tests::{
    assert_buffers_match, ep, render_single, rich_snapshot, test_config, with_render_state,
};
use super::snapshot::{ClientEndpointId, ClientEndpointStatus, ClientShellSnapshot};
use super::{ClientShellConfig, endpoint_sidebar, workspace};

fn buf_with_only_tab_bar(
    snap: &ClientShellSnapshot,
    cfg: &ClientShellConfig,
    width: u16,
    height: u16,
    tab_bar: Rect,
) -> Buffer {
    let mut buf = Buffer::empty(Rect::new(0, 0, width, height));
    let (mut ts, mut rt, mut hits) = (0, false, ShellHitMap::default());
    super::tabs::render_tab_bar(
        &mut buf, tab_bar, snap, cfg, &mut ts, &mut rt, None, &mut hits,
    );
    buf
}

#[test]
fn baseline_compact_and_hidden_modes_keep_cell_for_cell_parity() {
    let snap = rich_snapshot();
    for compact_sidebar in [false, true] {
        let mut omitted_raw = crate::config::Config::default();
        omitted_raw.ui.compact_sidebar = compact_sidebar;
        let omitted_cfg = ClientShellConfig::from_config(&omitted_raw, None, None, PathBuf::new());

        let mut explicit_raw = crate::config::Config::default();
        explicit_raw.ui.compact_sidebar = compact_sidebar;
        explicit_raw.ui.sidebar_collapsed_mode = SidebarCollapsedModeConfig::Compact;
        let explicit_cfg =
            ClientShellConfig::from_config(&explicit_raw, None, None, PathBuf::new());

        let (buf_a, hits_a, _) = render_single(80, 24, &omitted_cfg, &snap, UpdateBadge::None);
        let (buf_b, hits_b, layout) =
            render_single(80, 24, &explicit_cfg, &snap, UpdateBadge::None);
        assert_buffers_match(&buf_a, &buf_b);
        assert_eq!(hits_a.sidebar_toggle, hits_b.sidebar_toggle);
        assert_eq!(layout.sidebar, Rect::new(0, 0, 4, 24));

        let mut direct_buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        let mut direct_hits = ShellHitMap::default();
        workspace::render_collapsed_sidebar(
            &mut direct_buf,
            layout.sidebar,
            &snap,
            &explicit_cfg,
            None,
            &mut direct_hits,
            UpdateBadge::None,
        );
        let (mut ts, mut rt) = (0, false);
        super::tabs::render_tab_bar(
            &mut direct_buf,
            layout.tab_bar,
            &snap,
            &explicit_cfg,
            &mut ts,
            &mut rt,
            None,
            &mut direct_hits,
        );
        assert_buffers_match(&buf_b, &direct_buf);

        let mut hidden_cfg = test_config(SidebarCollapsedModeConfig::Hidden);
        hidden_cfg.compact_sidebar = compact_sidebar;
        let (hidden_buf, hidden_hits, hidden_layout) =
            render_single(80, 24, &hidden_cfg, &snap, UpdateBadge::None);
        assert_eq!(hidden_layout.sidebar, Rect::new(0, 0, 0, 24));
        assert!(hidden_layout.sidebar.is_empty());
        assert_eq!(hidden_layout.pane_surface.x, 0);
        assert_eq!(hidden_hits.sidebar_toggle, Rect::default());
        assert_buffers_match(
            &hidden_buf,
            &buf_with_only_tab_bar(&snap, &hidden_cfg, 80, 24, hidden_layout.tab_bar),
        );

        let endpoints = vec![
            ep(
                ClientEndpointId::Local,
                "local",
                ClientEndpointStatus::Online,
                Some(&snap),
            ),
            ep(
                ClientEndpointId::Remote("host-a".into()),
                "host-a",
                ClientEndpointStatus::Reconnecting,
                Some(&snap),
            ),
        ];
        let ep_sc = HashSet::new();
        let (mut ws_o, mut ws_e, mut ws_d, mut ws_h) = (0, 0, 0, 0);
        let (mut omit_m, mut expl_m, mut dir_m, mut hid_m) = (
            Buffer::empty(Rect::new(0, 0, 80, 24)),
            Buffer::empty(Rect::new(0, 0, 80, 24)),
            Buffer::empty(Rect::new(0, 0, 80, 24)),
            Buffer::empty(Rect::new(0, 0, 80, 24)),
        );
        let m_layout = explicit_cfg.layout_config().layout(80, 24, true, 1, 24);
        with_render_state(
            &endpoints,
            &ep_sc,
            AgentFolds::empty(),
            &mut ws_o,
            UpdateBadge::None,
            |s| {
                render_shell(&mut omit_m, m_layout, &snap, &omitted_cfg, s);
            },
        );
        with_render_state(
            &endpoints,
            &ep_sc,
            AgentFolds::empty(),
            &mut ws_e,
            UpdateBadge::None,
            |s| {
                render_shell(&mut expl_m, m_layout, &snap, &explicit_cfg, s);
            },
        );
        assert_buffers_match(&omit_m, &expl_m);
        with_render_state(
            &endpoints,
            &ep_sc,
            AgentFolds::empty(),
            &mut ws_d,
            UpdateBadge::None,
            |mut s| {
                let mut hits = ShellHitMap::default();
                endpoint_sidebar::render_collapsed(
                    &mut dir_m,
                    m_layout.sidebar,
                    &explicit_cfg,
                    &mut s,
                    &mut hits,
                );
                super::tabs::render_tab_bar(
                    &mut dir_m,
                    m_layout.tab_bar,
                    &snap,
                    &explicit_cfg,
                    &mut 0,
                    &mut false,
                    None,
                    &mut hits,
                );
            },
        );
        assert_buffers_match(&expl_m, &dir_m);

        let mh_layout = hidden_cfg.layout_config().layout(80, 24, true, 1, 24);
        assert_eq!(mh_layout.sidebar, Rect::new(0, 0, 0, 24));
        assert_eq!(mh_layout.pane_surface.x, 0);
        let mh_hits = with_render_state(
            &endpoints,
            &ep_sc,
            AgentFolds::empty(),
            &mut ws_h,
            UpdateBadge::None,
            |s| render_shell(&mut hid_m, mh_layout, &snap, &hidden_cfg, s),
        );
        assert!(mh_hits.sidebar_toggle.is_empty());
        assert_buffers_match(
            &hid_m,
            &buf_with_only_tab_bar(&snap, &hidden_cfg, 80, 24, mh_layout.tab_bar),
        );
    }
}
