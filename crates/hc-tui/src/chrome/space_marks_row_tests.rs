use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use super::ClientShellConfig;
use super::agent_rows::AgentRow;
use super::palette::Palette;
use super::sidebar_compact::CompactRenderContext;
use super::sidebar_compact_agent_row::{CompactAgentMeta, render_compact_agent_row};
use super::sidebar_compact_workspace_row::{CompactWorkspaceFlags, render_compact_workspace_row};
use super::snapshot::{ClientEndpointId, ClientShellSnapshot, ClientShellWorkspace};
use super::status::AgentStatus;
use super::workspace::WorkspaceEntry;
use crate::config::{Config, SpaceIdentityMarkStyle, StatusIndicatorStyle};

#[test]
fn narrow_width_and_age_boundary_omit_mark_or_age_without_collision() {
    let palette = Palette::catppuccin();
    let ws = ClientShellWorkspace {
        workspace_id: "ws-1".into(),
        active_tab_id: "tab-1".into(),
        new_workspace_cwd: "/home/user".into(),
        number: 1,
        label: "acme-shop".into(),
        folder_name: None,
        custom_label: true,
        branch: None,
        git_ahead_behind: None,
        tokens: Vec::new(),
        checkout: None,
        worktree: None,
        focused: false,
        agent_status: AgentStatus::Working,
    };
    let snap = ClientShellSnapshot {
        boot_id: "boot-1".into(),
        revision: 1,
        focused_workspace_id: Some("ws-1".into()),
        focused_tab_id: None,
        focused_pane_id: None,
        tab_bar_right: Vec::new(),
        tab_bar_right_separator: String::new(),
        agent_order: Vec::new(),
        agent_view_label: None,
        workspaces: vec![ws],
        tabs: Vec::new(),
        panes: Vec::new(),
        agents: Vec::new(),
        commands: Vec::new(),
    };
    let collapsed = HashSet::new();
    let entry = WorkspaceEntry {
        index: 0,
        indented: false,
        last_child: false,
    };

    let render_ws = |width: u16| {
        let mut buf = Buffer::empty(Rect::new(0, 0, width, 1));
        let flags = CompactWorkspaceFlags {
            status: AgentStatus::Working,
            focused: false,
            selected: false,
            navigating: false,
            dragged: false,
            stale: false,
        };
        render_compact_workspace_row(
            &mut buf,
            Rect::new(0, 0, width, 1),
            Rect::new(0, 0, width, 1),
            &snap,
            &entry,
            &snap.workspaces[0],
            flags,
            StatusIndicatorStyle::Dots,
            SpaceIdentityMarkStyle::Letter,
            &collapsed,
            &palette,
        );
        buf
    };
    let ws5 = render_ws(5);
    assert_eq!((ws5[(1, 0)].bg, ws5[(4, 0)].symbol()), (Color::Reset, "●"));
    let _ = render_ws(2);
    let _ = render_ws(1);

    let t0 = Instant::now();
    let now = t0 + Duration::from_secs(300);
    let mut since = HashMap::new();
    since.insert((ClientEndpointId::Local, "t1".into()), t0);
    let compact = CompactRenderContext {
        status_since: Some(&since),
        now: Some(now),
    };
    let row = AgentRow {
        pane_id: "t1".into(),
        workspace_id: "ws-1".into(),
        status: AgentStatus::Working,
        age: None,
        names_space: false,
        focused: false,
        rows: Vec::new(),
        levels: Vec::new(),
        parent_toggle: None,
        hides_focused: false,
        compact: true,
    };
    let render_ag = |width: u16, style: SpaceIdentityMarkStyle, ctx: CompactRenderContext<'_>| {
        let mut cfg = Config::default();
        cfg.ui.compact_sidebar = true;
        cfg.ui.status_indicators = StatusIndicatorStyle::Dots;
        cfg.ui.space_identity_marks = style;
        let shell = ClientShellConfig::from_config(&cfg, None, None, std::path::PathBuf::new());
        let mut buf = Buffer::empty(Rect::new(0, 0, width, 1));
        let meta = CompactAgentMeta {
            workspace_id: "ws-1",
            workspace_label: "acme-shop",
            tab_label: None,
            worker_name: None,
            status_msg: None,
        };
        render_compact_agent_row(
            &mut buf,
            Rect::new(0, 0, width, 1),
            &row,
            &ClientEndpointId::Local,
            meta,
            None,
            false,
            &shell,
            ctx,
        );
        buf
    };

    let no_mark = render_ag(10, SpaceIdentityMarkStyle::None, compact);
    let no_mark_line: String = (0..10).map(|x| no_mark[(x, 0)].symbol()).collect();
    assert!(no_mark_line.contains("5m"), "{no_mark_line:?}");

    let with_mark = render_ag(10, SpaceIdentityMarkStyle::Letter, compact);
    let with_mark_line: String = (0..10).map(|x| with_mark[(x, 0)].symbol()).collect();
    assert!(!with_mark_line.contains("5m"), "{with_mark_line:?}");
    assert_eq!(
        (with_mark[(1, 0)].symbol(), with_mark[(1, 0)].bg),
        ("A", palette.green)
    );
    assert_eq!(with_mark[(9, 0)].symbol(), "●");

    let ag5 = render_ag(
        5,
        SpaceIdentityMarkStyle::Letter,
        CompactRenderContext::empty(),
    );
    assert_eq!((ag5[(1, 0)].bg, ag5[(4, 0)].symbol()), (Color::Reset, "●"));
    let _ = render_ag(
        1,
        SpaceIdentityMarkStyle::Letter,
        CompactRenderContext::empty(),
    );
}
