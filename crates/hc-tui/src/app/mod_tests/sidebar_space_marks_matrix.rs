//! Cross-section, multi-endpoint, sort, hierarchy, and column-clearance tests for Phase 4 marks.

use super::sidebar_space_marks::{build_app, draw_at, inject_worktree, tabbed_agent};
use super::worker_fixture::press;
use super::*;
use crate::chrome::space_marks::space_identity_mark;
use crate::chrome::status::{AgentStatus, status_color, status_icon};
use crate::config::AgentPanelSortConfig::{Priority, Spaces};
use crate::config::SpaceIdentityMarkStyle;
use crate::sidebar::fixture::{agent, machine};
use ratatui::style::Color;
use std::time::Duration;

#[tokio::test]
async fn marks_match_between_workspace_and_agents_across_sections_sorts_and_endpoints() {
    let t0 = Instant::now();
    for style in [
        SpaceIdentityMarkStyle::Color,
        SpaceIdentityMarkStyle::Letter,
    ] {
        for sort in [Spaces, Priority] {
            let mut app = build_app(
                vec![
                    tabbed_agent("p1", None, "acme-shop", "web", "working", None, 0),
                    tabbed_agent("t1", None, "acme-shop", "api", "working", None, 1),
                    tabbed_agent("t2", None, "api-server", "tab", "idle", None, 2),
                    tabbed_agent("t3", None, "tmp-space", "tab", "working", None, 3),
                    tabbed_agent("host-a/t4", None, "remote-api", "tab", "blocked", None, 4),
                ],
                vec![machine("host-a", "connected")],
                |cfg| {
                    cfg.ui.space_identity_marks = style;
                    cfg.ui.agent_panel_sort = sort;
                    cfg.ui.pinned_agents = true;
                    cfg.ui.fold_idle_agents = true;
                },
            );
            app.shell_state.pinned_agents.insert("p1".into());
            app.shell_state.agent_idle_group_expanded = Some(true);
            if let Some(blank) = app
                .projection
                .snapshot
                .workspaces
                .iter_mut()
                .find(|w| w.label == "tmp-space")
            {
                blank.label = "   ".into();
            }
            app.projection.endpoints[0].snapshot = Some(Box::new(app.projection.snapshot.clone()));
            let backend = draw_at(&mut app, 80, 34, t0);
            let (palette, buf) = (&app.shell.palette, backend.buffer());

            for ep in &app.projection.endpoints {
                let Some(snap) = ep.snapshot.as_deref() else {
                    continue;
                };
                for ws in &snap.workspaces {
                    let expected =
                        space_identity_mark(&ws.label, &ws.workspace_id, style, palette).unwrap();
                    let ws_r = app
                        .hit_map
                        .workspaces
                        .iter()
                        .find(|h| {
                            h.endpoint_id == ep.endpoint_id && h.workspace_id == ws.workspace_id
                        })
                        .unwrap()
                        .rect;
                    let wc = &buf[(ws_r.x + 3, ws_r.y)];
                    let wcolor = if style == SpaceIdentityMarkStyle::Color {
                        wc.fg
                    } else {
                        wc.bg
                    };
                    assert_eq!(
                        (wc.symbol(), wcolor),
                        (expected.glyph.to_string().as_str(), expected.color)
                    );
                    assert_ne!(wcolor, palette.red);

                    for pid in snap
                        .panes
                        .iter()
                        .filter(|p| {
                            snap.tabs
                                .iter()
                                .any(|t| t.tab_id == p.tab_id && t.workspace_id == ws.workspace_id)
                        })
                        .map(|p| &p.pane_id)
                    {
                        let ag_r = app
                            .hit_map
                            .endpoint_agents
                            .iter()
                            .find(|(_, e, id)| e == &ep.endpoint_id && id == pid)
                            .unwrap()
                            .0;
                        let ac = &buf[(ag_r.x + 1, ag_r.y)];
                        let acolor = if style == SpaceIdentityMarkStyle::Color {
                            ac.fg
                        } else {
                            ac.bg
                        };
                        assert_eq!(
                            (ac.symbol(), acolor),
                            (expected.glyph.to_string().as_str(), expected.color)
                        );
                    }
                }
            }
        }
    }
}

#[tokio::test]
async fn children_and_headers_omit_marks_while_flat_workers_show_marks_and_clear_columns() {
    let t0 = Instant::now();
    let fixture = || {
        vec![
            tabbed_agent("t1", Some("lead"), "acme-shop", "build", "working", None, 0),
            tabbed_agent(
                "t2",
                Some("helper-a"),
                "acme-shop",
                "",
                "idle",
                Some("t1"),
                1,
            ),
            tabbed_agent(
                "t3",
                Some("helper-b"),
                "acme-shop",
                "",
                "blocked",
                Some("t1"),
                2,
            ),
            tabbed_agent("t4", None, "auth-flow", "web", "working", None, 3),
            tabbed_agent("t5", None, "api-server", "tab", "idle", None, 4),
        ]
    };

    let mut nested = build_app(fixture(), vec![], |cfg| {
        cfg.ui.space_identity_marks = SpaceIdentityMarkStyle::Letter;
        cfg.ui.fold_worker_helpers = true;
        cfg.ui.fold_idle_agents = true;
        cfg.ui.pinned_agents = true;
    });
    nested.shell_state.pinned_agents.insert("t4".into());
    inject_worktree(&mut nested, "acme-shop", "auth-flow");
    let palette = nested.shell.palette.clone();
    let mark_fills = [
        palette.teal,
        palette.blue,
        palette.mauve,
        palette.peach,
        palette.green,
        palette.yellow,
    ];
    let buf_folded = draw_at(&mut nested, 80, 32, t0);
    for (y, line) in screen_lines(&buf_folded).iter().enumerate() {
        let trimmed = line.trim_start();
        if line.contains("+1 helper")
            || trimmed.starts_with("idle ")
            || trimmed.starts_with("pinned ")
            || trimmed.starts_with("▾ ")
            || trimmed.starts_with("▸ ")
        {
            assert!(
                (0..27).all(|x| !mark_fills.contains(&buf_folded.buffer()[(x, y as u16)].bg)),
                "{line:?}"
            );
        }
    }

    nested
        .shell_state
        .expanded_agent_helpers
        .insert("t1".into());
    let buf_nested = draw_at(&mut nested, 80, 32, t0);
    let lines = screen_lines(&buf_nested);
    let child_ws = nested
        .hit_map
        .workspaces
        .iter()
        .find(|h| lines[h.rect.y as usize].contains("auth-flow"))
        .unwrap()
        .rect;
    let ccell = &buf_nested.buffer()[(child_ws.x + 1, child_ws.y)];
    assert_eq!(ccell.symbol(), "└");
    assert!(ccell.bg == Color::Reset || ccell.bg == palette.panel_bg);
    for helper in ["t2", "t3"] {
        let hr = nested
            .hit_map
            .agents
            .iter()
            .find(|(_, id)| id == helper)
            .unwrap()
            .0;
        let sym = buf_nested.buffer()[(hr.x + 1, hr.y)].symbol();
        assert!(sym == "├" || sym == "└", "got {sym:?}");
        assert!(!mark_fills.contains(&buf_nested.buffer()[(hr.x + 1, hr.y)].bg));
    }

    for (sort, nest) in [(Spaces, false), (Priority, true)] {
        let mut flat = build_app(fixture(), vec![], |cfg| {
            cfg.ui.space_identity_marks = SpaceIdentityMarkStyle::Letter;
            cfg.ui.agent_panel_sort = sort;
            cfg.ui.nest_worker_terminals = nest;
        });
        let fbuf = draw_at(&mut flat, 80, 32, t0);
        let hr = flat
            .hit_map
            .agents
            .iter()
            .find(|(_, id)| id == "t2")
            .unwrap()
            .0;
        assert_eq!(
            (
                fbuf.buffer()[(hr.x + 1, hr.y)].symbol(),
                fbuf.buffer()[(hr.x + 1, hr.y)].bg
            ),
            ("A", palette.green)
        );
    }

    let mut col_app = build_app(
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
            tabbed_agent("t3", None, "auth-flow", "tab", "idle", None, 2),
        ],
        vec![],
        |cfg| {
            cfg.ui.space_identity_marks = SpaceIdentityMarkStyle::Letter;
            cfg.ui.fold_worker_helpers = true;
        },
    );
    col_app.sync_agent_status_clock(t0);
    let mut updated: Vec<_> = col_app
        .view
        .inventory
        .terminals()
        .values()
        .cloned()
        .collect();
    if let Some(t1) = updated.iter_mut().find(|t| t.address == "t1") {
        t1.records.clear();
        t1.status = agent("t1", "idle").status;
    }
    col_app.view.inventory_mut().replace(2, updated);
    col_app.refresh_projection();
    let t_stamp = Instant::now();
    inject_worktree(&mut col_app, "acme-shop", "auth-flow");
    let cb = draw_at(&mut col_app, 80, 30, t_stamp + Duration::from_secs(300));
    let ws_hit = col_app.hit_map.workspaces[0].clone();
    let dot_x = ws_hit.rect.right() - 1;
    assert_eq!(
        cb.buffer()[(dot_x, ws_hit.rect.y)].symbol(),
        status_icon(AgentStatus::Blocked, col_app.shell.status_indicators)
    );
    assert_eq!(
        cb.buffer()[(dot_x, ws_hit.rect.y)].fg,
        status_color(AgentStatus::Blocked, &palette)
    );
    let (wt_toggle, group_key) = ws_hit.group_toggle.unwrap();
    assert!(wt_toggle.x < dot_x);
    press(&mut col_app, wt_toggle);
    assert!(col_app.shell_state.collapsed_groups.contains(&group_key));

    let ag = col_app
        .hit_map
        .agents
        .iter()
        .find(|(_, id)| id == "t1")
        .unwrap()
        .0;
    let ag_dot_x = ag.right() - 1;
    let (helper_rect, _, helper_id) = col_app.hit_map.extra.agent_helper_toggles[0].clone();
    assert!(helper_rect.x < ag_dot_x);
    let age_col = screen_lines(&cb)[ag.y as usize].find("5m").unwrap() as u16;
    assert!(age_col > ag.x + 6);
    press(&mut col_app, helper_rect);
    assert!(
        col_app
            .shell_state
            .expanded_agent_helpers
            .contains(&helper_id)
    );
}
