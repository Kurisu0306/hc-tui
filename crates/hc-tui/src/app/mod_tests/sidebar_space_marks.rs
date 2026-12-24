//! End-to-end tests for Phase 4 opt-in space identity marks (`none | color | letter`).

use super::endpoint_nav::pending_attach;
use super::*;
use crate::chrome::navigate::navigation_target;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellWorktree};
use crate::chrome::space_marks::space_identity_mark;
use crate::chrome::workspace::{workspace_active_background, workspace_selection_background};
use crate::config::AgentPanelSortConfig::Spaces;
use crate::config::SpaceIdentityMarkStyle;
use crate::sidebar::fixture::{agent, machine};
use hc_proto::terminal::Terminal as ProtoTerminal;
use ratatui::style::{Color, Modifier};
use std::path::PathBuf;

pub(super) fn tabbed_agent(
    address: &str,
    name: Option<&str>,
    space: &str,
    tab: &str,
    status: &str,
    parent: Option<&str>,
    created_ms: u64,
) -> ProtoTerminal {
    let mut term = agent(address, status);
    term.name = name.map(str::to_owned);
    term.parent = parent.map(str::to_owned);
    term.created_ms = created_ms;
    if parent.is_none() {
        term.labels.insert("herdr.space".into(), space.into());
        term.labels.insert("herdr.tab".into(), tab.into());
    } else if !space.is_empty() {
        term.cwd = format!("/home/user/{space}");
    }
    term
}

pub(super) fn draw_at(
    app: &mut App,
    w: u16,
    h: u16,
    now: Instant,
) -> ratatui::backend::TestBackend {
    app.area = (w, h);
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|frame| draw::draw(app, frame, now)).unwrap();
    terminal.backend().clone()
}

pub(super) fn build_app(
    terms: Vec<ProtoTerminal>,
    machines: Vec<hc_proto::machine::MachineView>,
    configure: impl FnOnce(&mut crate::config::Config),
) -> App {
    let mut cfg = crate::config::Config::default();
    cfg.ui.agent_panel_sort = Spaces;
    cfg.ui.agent_panel_space_headers = true;
    cfg.ui.compact_sidebar = true;
    cfg.ui.sidebar_search_bar = true;
    configure(&mut cfg);
    let live = cfg.live_keybinds();
    let shell = crate::chrome::ClientShellConfig::from_config(&cfg, None, None, PathBuf::new());
    let (accepted, _rx) = mpsc::channel(8);
    let (rpc, sub) = crate::testcore::openers(accepted);
    let watcher = Watcher::with_openers(
        rpc,
        sub,
        hc_proto::watch::WatchParams {
            traversal: Some(crate::project::agent_traversal),
            ..hc_proto::watch::WatchParams::default()
        },
    );
    let mut app = App::new(
        watcher,
        Arc::new(|_| Box::pin(std::future::pending())),
        live,
        shell,
        Arc::new(Probe::default()),
    );
    app.area = (80, 30);
    app.sidebar_width = 28;
    pending_attach(&mut app);
    let mut view = View {
        link: hc_proto::watch::Link::Online,
        rpc: hc_proto::watch::Link::Online,
        core: Some(hc_proto::hello::CoreInfo {
            id: "id-local".into(),
            name: "local".into(),
            hostname: None,
        }),
        machines: Some(machines),
        ..Default::default()
    };
    view.inventory_mut().replace(1, terms);
    app.view = view;
    app.focused = app
        .view
        .inventory
        .terminals()
        .values()
        .next()
        .map(|t| t.address.clone());
    app.refresh_projection();
    app
}

pub(super) fn inject_worktree(app: &mut App, main_label: &str, linked_label: &str) {
    for ws in &mut app.projection.snapshot.workspaces {
        if ws.label == main_label {
            ws.branch = Some("main".into());
            ws.worktree = Some(ClientShellWorktree {
                key: "repo".into(),
                label: "main".into(),
                is_linked_worktree: false,
            });
        } else if ws.label == linked_label {
            ws.custom_label = false;
            ws.branch = Some(format!("wt/{linked_label}"));
            ws.worktree = Some(ClientShellWorktree {
                key: "repo".into(),
                label: linked_label.into(),
                is_linked_worktree: true,
            });
        }
    }
    app.projection.endpoints[0].snapshot = Some(Box::new(app.projection.snapshot.clone()));
}

fn cell(buf: &ratatui::buffer::Buffer, x: u16, y: u16) -> (&str, Color, Color) {
    let c = &buf[(x, y)];
    (c.symbol(), c.fg, c.bg)
}

fn assert_buffers_identical(
    left: &ratatui::backend::TestBackend,
    right: &ratatui::backend::TestBackend,
) {
    let (lbuf, rbuf) = (left.buffer(), right.buffer());
    assert_eq!(lbuf.area, rbuf.area);
    for y in 0..lbuf.area.height {
        for x in 0..lbuf.area.width {
            let (lc, rc) = (&lbuf[(x, y)], &rbuf[(x, y)]);
            assert_eq!(
                (lc.symbol(), lc.fg, lc.bg, lc.modifier),
                (rc.symbol(), rc.fg, rc.bg, rc.modifier),
                "cell mismatch at ({x}, {y})"
            );
        }
    }
}

fn render_with_drag(
    app: &mut App,
    dragged_id: &str,
    now: Instant,
) -> (ratatui::buffer::Buffer, crate::chrome::render::ShellHitMap) {
    let layout = app.shell.layout_config().layout(80, 30, false, 1, 28);
    let mut buf = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 80, 30));
    let state = crate::chrome::render::ShellRenderState {
        machine_diagnostics: &app.shell_state.machine_diagnostics,
        endpoints: &app.projection.endpoints,
        active_endpoint_id: &app.projection.active_endpoint_id,
        collapsed_endpoints: &app.shell_state.collapsed_endpoints,
        collapsed_groups: &app.shell_state.collapsed_groups,
        remote_collapsed_groups: &app.shell_state.remote_collapsed_groups,
        agent_folds: crate::chrome::agent_folds::AgentFolds {
            local: &app.shell_state.collapsed_agent_spaces,
            remote: &app.shell_state.remote_collapsed_agent_spaces,
            expanded_helpers_local: &app.shell_state.expanded_agent_helpers,
            expanded_helpers_remote: &app.shell_state.remote_expanded_agent_helpers,
            idle_expanded: false,
            pinned_local: &app.shell_state.pinned_agents,
            pinned_remote: &app.shell_state.remote_pinned_agents,
            pinned_expanded: true,
            filter: None,
        },
        workspace_scroll: &mut app.shell_state.workspace_scroll,
        agent_scroll: &mut app.shell_state.agent_scroll,
        tab_scroll: &mut app.shell_state.tab_scroll,
        reveal_focused_workspace: &mut app.shell_state.reveal_focused_workspace,
        reveal_focused_tab: &mut app.shell_state.reveal_focused_tab,
        reveal_focused_agent: &mut app.shell_state.reveal_focused_agent,
        active_worker_popup: None,
        sidebar_collapsed: false,
        sidebar_section_split: app.shell_state.sidebar_section_split,
        tab_drag_insert_index: None,
        selected_workspace_id: None,
        reveal_navigation_workspace: &mut app.shell_state.reveal_navigation_workspace,
        dragged_workspace_id: Some(dragged_id),
        workspace_drop_indicator_row: None,
        update_badge: crate::chrome::render::UpdateBadge::new(None, None),
        compact: app
            .shell_state
            .agent_status_clock
            .compact_context(true, now),
    };
    let hits = crate::chrome::render::render_shell(
        &mut buf,
        layout,
        &app.projection.snapshot,
        &app.shell,
        state,
    );
    (buf, hits)
}

#[tokio::test]
async fn opt_in_parity_none_and_non_compact_match_baseline_cell_for_cell() {
    let fixture = || {
        vec![
            tabbed_agent("t1", Some("lead"), "acme-shop", "build", "working", None, 0),
            tabbed_agent(
                "t2",
                Some("helper"),
                "acme-shop",
                "",
                "blocked",
                Some("t1"),
                1,
            ),
            tabbed_agent("t3", None, "api-server", "tab", "idle", None, 2),
        ]
    };
    let t0 = Instant::now();
    let mut compact_default = build_app(fixture(), vec![], |_| {});
    let mut compact_none = build_app(fixture(), vec![], |cfg| {
        cfg.ui.space_identity_marks = SpaceIdentityMarkStyle::None;
    });
    assert_buffers_identical(
        &draw_at(&mut compact_default, 80, 30, t0),
        &draw_at(&mut compact_none, 80, 30, t0),
    );

    let mut base = build_app(fixture(), vec![], |cfg| {
        cfg.ui.compact_sidebar = false;
        cfg.ui.sidebar_search_bar = false;
    });
    let base_buf = draw_at(&mut base, 80, 30, t0);
    for style in [
        SpaceIdentityMarkStyle::Color,
        SpaceIdentityMarkStyle::Letter,
    ] {
        let mut alt = build_app(fixture(), vec![], |cfg| {
            cfg.ui.compact_sidebar = false;
            cfg.ui.sidebar_search_bar = true;
            cfg.ui.space_identity_marks = style;
        });
        assert_buffers_identical(&base_buf, &draw_at(&mut alt, 80, 30, t0));
    }
}

#[tokio::test]
async fn focused_dragged_navigated_and_stale_focused_preserve_mark_contrast() {
    let t0 = Instant::now();
    let mut l_app = build_app(
        vec![tabbed_agent(
            "t1",
            None,
            "acme-shop",
            "tab",
            "working",
            None,
            0,
        )],
        vec![],
        |cfg| cfg.ui.space_identity_marks = SpaceIdentityMarkStyle::Letter,
    );
    let palette = l_app.shell.palette.clone();
    let ws_id = l_app.projection.snapshot.workspaces[0].workspace_id.clone();
    let mark = space_identity_mark(
        "acme-shop",
        &ws_id,
        SpaceIdentityMarkStyle::Letter,
        &palette,
    )
    .unwrap();

    let f_buf = draw_at(&mut l_app, 80, 30, t0);
    let (ws, ag) = (l_app.hit_map.workspaces[0].rect, l_app.hit_map.agents[0].0);
    assert_eq!(
        cell(f_buf.buffer(), ws.x + 1, ws.y),
        ("A", palette.panel_bg, mark.color)
    );
    assert_eq!(
        f_buf.buffer()[(ws.x + 3, ws.y)].bg,
        workspace_active_background(&palette, false)
    );
    assert_eq!(
        cell(f_buf.buffer(), ag.x + 1, ag.y),
        ("A", palette.panel_bg, mark.color)
    );
    assert_eq!(f_buf.buffer()[(ag.x + 3, ag.y)].bg, palette.active_row_bg);

    l_app.navigate_target = navigation_target(
        &l_app.projection.endpoints,
        &ClientEndpointId::Local,
        &ws_id,
    );
    let n_buf = draw_at(&mut l_app, 80, 30, t0);
    let nws = l_app.hit_map.workspaces[0].rect;
    assert_eq!(
        cell(n_buf.buffer(), nws.x + 1, nws.y),
        ("A", palette.panel_bg, mark.color)
    );
    assert_eq!(
        n_buf.buffer()[(nws.x + 3, nws.y)].bg,
        workspace_selection_background(&palette)
    );
    l_app.navigate_target = None;

    let (d_buf, d_hits) = render_with_drag(&mut l_app, &ws_id, t0);
    let dws = d_hits.workspaces[0].rect;
    assert_eq!(
        cell(&d_buf, dws.x + 1, dws.y),
        ("A", palette.panel_bg, mark.color)
    );
    assert_eq!(d_buf[(dws.x + 3, dws.y)].bg, palette.surface1);

    let mut c_app = build_app(
        vec![tabbed_agent(
            "t1",
            None,
            "acme-shop",
            "tab",
            "working",
            None,
            0,
        )],
        vec![],
        |cfg| {
            cfg.ui.space_identity_marks = SpaceIdentityMarkStyle::Color;
        },
    );
    let c_buf = draw_at(&mut c_app, 80, 30, t0);
    let (cws, cag) = (c_app.hit_map.workspaces[0].rect, c_app.hit_map.agents[0].0);
    assert_eq!(
        cell(c_buf.buffer(), cws.x + 1, cws.y),
        (
            "▪",
            mark.color,
            workspace_active_background(&palette, false)
        )
    );
    assert_eq!(
        cell(c_buf.buffer(), cag.x + 1, cag.y),
        ("▪", mark.color, palette.active_row_bg)
    );
    let (dc_buf, dc_hits) = render_with_drag(&mut c_app, &ws_id, t0);
    let dcws = dc_hits.workspaces[0].rect;
    assert_eq!(
        cell(&dc_buf, dcws.x + 1, dcws.y),
        ("▪", mark.color, palette.surface1)
    );

    let mut s_app = build_app(
        vec![
            tabbed_agent("t1", None, "acme-shop", "tab", "working", None, 0),
            tabbed_agent("host-b/t3", None, "staging-box", "tab", "idle", None, 1),
        ],
        vec![machine("host-b", "unreachable")],
        |cfg| cfg.ui.space_identity_marks = SpaceIdentityMarkStyle::Letter,
    );
    s_app.projection.active_endpoint_id = ClientEndpointId::Remote("host-b".into());
    if let Some(snap) = s_app.projection.endpoints[1].snapshot.as_deref_mut() {
        snap.workspaces[0].focused = true;
    }
    let s_buf = draw_at(&mut s_app, 80, 30, t0);
    let host_b = ClientEndpointId::Remote("host-b".into());
    let sws = s_app
        .hit_map
        .workspaces
        .iter()
        .find(|h| h.endpoint_id == host_b)
        .unwrap()
        .rect;
    let sag = s_app
        .hit_map
        .endpoint_agents
        .iter()
        .find(|(_, ep, _)| ep == &host_b)
        .unwrap()
        .0;
    for (x, y) in [(sws.x + 3, sws.y), (sag.x + 1, sag.y)] {
        assert_eq!(
            cell(s_buf.buffer(), x, y),
            ("S", palette.panel_bg, palette.overlay0)
        );
        assert!(s_buf.buffer()[(x, y)].modifier.contains(Modifier::DIM));
    }
}
