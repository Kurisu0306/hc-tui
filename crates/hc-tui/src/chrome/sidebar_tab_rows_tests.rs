use std::collections::HashSet;

use ratatui::{buffer::Buffer, layout::Rect};

use super::*;
use crate::chrome::render::ShellHitMap;
use crate::chrome::snapshot::{ClientShellPane, ClientShellTab, ClientShellWorktree};

fn workspace(id: &str, active_tab: &str) -> ClientShellWorkspace {
    ClientShellWorkspace {
        workspace_id: id.into(),
        active_tab_id: active_tab.into(),
        new_workspace_cwd: "/home/user".into(),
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
        agent_status: AgentStatus::Unknown,
    }
}

fn tab(workspace_id: &str, id: &str, status: AgentStatus) -> ClientShellTab {
    ClientShellTab {
        tab_id: id.into(),
        workspace_id: workspace_id.into(),
        number: 1,
        label: id.into(),
        custom_label: false,
        zoomed: false,
        focused: false,
        agent_status: status,
    }
}

fn agent(tab: &ClientShellTab, pane_id: &str, status: AgentStatus) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: tab.workspace_id.clone(),
        tab_id: tab.tab_id.clone(),
        name: Some(format!("n-{pane_id}")),
        parent: None,
        display_agent: None,
        agent: None,
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: status,
        reason: None,
        status_ms: None,
        status_msg: None,
        state_change_seq: 0,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
        worker_popup: false,
    }
}

fn snapshot(
    workspaces: Vec<ClientShellWorkspace>,
    tabs: Vec<ClientShellTab>,
    agents: Vec<ClientShellAgent>,
) -> ClientShellSnapshot {
    ClientShellSnapshot {
        boot_id: "boot".into(),
        revision: 1,
        focused_workspace_id: None,
        focused_tab_id: None,
        focused_pane_id: None,
        tab_bar_right: Vec::new(),
        tab_bar_right_separator: String::new(),
        agent_order: Vec::new(),
        agent_view_label: None,
        workspaces,
        tabs,
        panes: Vec::<ClientShellPane>::new(),
        agents,
        commands: Vec::new(),
    }
}

/// Each row as `depth:label:status`, with `*` on the active tab.
fn summary(rows: &[ChildRow]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            let star = if row.active { "*" } else { "" };
            format!("{}:{}{star}:{:?}", row.depth(), row.label, row.status)
        })
        .collect()
}

#[test]
fn a_single_plain_tab_gets_no_children() {
    let one = tab("w", "main", AgentStatus::Working);
    let lone = agent(&one, "p1", AgentStatus::Working);
    let snap = snapshot(vec![workspace("w", "main")], vec![one], vec![lone]);
    assert!(child_rows(&snap, &snap.workspaces[0]).is_empty());
}

#[test]
fn two_tabs_list_every_tab_and_a_zero_agent_tab_stays_unknown() {
    let api = tab("w", "api", AgentStatus::Working);
    let shell = tab("w", "shell", AgentStatus::Unknown);
    let busy = agent(&api, "p1", AgentStatus::Working);
    let snap = snapshot(vec![workspace("w", "shell")], vec![api, shell], vec![busy]);
    let rows = child_rows(&snap, &snap.workspaces[0]);
    assert_eq!(summary(&rows), ["0:api:Working", "0:shell*:Unknown"]);
    assert_eq!(
        rows[1].target,
        WorkspaceChild::Tab {
            workspace_id: "w".into(),
            tab_id: "shell".into()
        }
    );
}

#[test]
fn a_single_tab_shows_no_rows_even_with_a_custom_label() {
    let mut named = tab("w", "deploy", AgentStatus::Idle);
    named.custom_label = true;
    let busy = agent(&named, "p1", AgentStatus::Working);
    let snap = snapshot(vec![workspace("w", "deploy")], vec![named], vec![busy]);
    assert!(child_rows(&snap, &snap.workspaces[0]).is_empty());
}

#[test]
fn a_tab_with_two_visible_agents_lists_them_and_hidden_workers_get_no_row() {
    let web = tab("w", "web", AgentStatus::Blocked);
    let first = agent(&web, "p1", AgentStatus::Idle);
    let second = agent(&web, "p2", AgentStatus::Working);
    let mut worker = agent(&web, "p3", AgentStatus::Blocked);
    worker.worker_popup = true;
    let snap = snapshot(
        vec![workspace("w", "web")],
        vec![web.clone()],
        vec![first.clone(), second, worker.clone()],
    );
    let rows = child_rows(&snap, &snap.workspaces[0]);
    assert_eq!(
        summary(&rows),
        ["0:web*:Blocked", "1:n-p1:Idle", "1:n-p2:Working"]
    );
    assert_eq!(
        rows[1].target,
        WorkspaceChild::Agent {
            pane_id: "p1".into()
        }
    );

    // One visible agent plus a hidden worker is below the threshold.
    let snap = snapshot(vec![workspace("w", "web")], vec![web], vec![first, worker]);
    assert!(child_rows(&snap, &snap.workspaces[0]).is_empty());
}

#[test]
fn agent_rows_are_named_by_pane_name_then_title_then_app_then_pane_id() {
    let web = tab("w", "web", AgentStatus::Working);
    // Agents of one app, as a tab with several Claude Code panes has.
    let claude = |pane_id: &str, name: Option<&str>, title: Option<&str>| {
        let mut row = agent(&web, pane_id, AgentStatus::Working);
        row.name = name.map(Into::into);
        row.title = title.map(Into::into);
        row.display_agent = Some("Claude Code".into());
        row.agent = Some("claude-code".into());
        row
    };
    let mut app_only = claude("p5", None, Some("  "));
    app_only.display_agent = None;
    let mut bare = claude("p6", Some(""), None);
    bare.display_agent = None;
    bare.agent = None;
    let snap = snapshot(
        vec![workspace("w", "web")],
        vec![web.clone()],
        vec![
            claude("p1", Some("api-review"), Some("Review the parser")),
            claude("p2", None, Some("Review the parser")),
            claude("p3", None, Some("Fix the build")),
            claude("p4", None, None),
            app_only,
            bare,
        ],
    );
    let labels = child_rows(&snap, &snap.workspaces[0])
        .into_iter()
        .map(|row| row.label)
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        [
            "web",
            // The pane name wins over the title.
            "api-review",
            // Same app, told apart by their titles.
            "Review the parser",
            "Fix the build",
            // No name or title: the display name, else the app.
            "Claude Code",
            "claude-code",
            // Nothing else: the pane id.
            "p6",
        ]
    );
}

#[test]
fn a_collapsed_worktree_group_shows_only_the_parents_own_tabs() {
    let tree = |linked: bool| {
        Some(ClientShellWorktree {
            key: "repo".into(),
            label: "repo".into(),
            is_linked_worktree: linked,
        })
    };
    let mut parent = workspace("main", "a");
    parent.worktree = tree(false);
    let mut linked = workspace("feature", "c");
    linked.worktree = tree(true);
    let snap = snapshot(
        vec![parent, linked],
        vec![
            tab("main", "a", AgentStatus::Idle),
            tab("main", "b", AgentStatus::Idle),
            tab("feature", "c", AgentStatus::Blocked),
            tab("feature", "d", AgentStatus::Idle),
        ],
        Vec::new(),
    );
    let collapsed = HashSet::from(["repo".to_owned()]);
    let entries = crate::chrome::sidebar_render::workspace_entries(&snap, &collapsed);
    assert_eq!(entries.len(), 1, "the linked child is folded away");
    let rows = child_rows(&snap, &snap.workspaces[entries[0].index]);
    assert_eq!(summary(&rows), ["0:a*:Idle", "0:b:Idle"]);
}

fn rows_of(count: usize) -> Vec<ChildRow> {
    let tabs = (0..count)
        .map(|index| tab("w", &format!("t{index}"), AgentStatus::Idle))
        .collect::<Vec<_>>();
    let snap = snapshot(vec![workspace("w", "t0")], tabs, Vec::new());
    child_rows(&snap, &snap.workspaces[0])
}

#[test]
fn the_cap_ends_with_a_more_row_only_when_rows_are_cut() {
    // Exact fit: every row, no `+N more`.
    let fit = fit_children(rows_of(3), "w", 3);
    assert_eq!(summary(&fit), ["0:t0*:Idle", "0:t1:Idle", "0:t2:Idle"]);
    assert!(fit[2].last && !fit[1].last);

    // Cut: budget - 1 rows, then `+N more` counting the rest.
    let cut = fit_children(rows_of(5), "w", 3);
    assert_eq!(
        summary(&cut),
        ["0:t0*:Idle", "0:t1:Idle", "0:+3 more:Unknown"]
    );
    assert_eq!(
        cut[2].target,
        WorkspaceChild::More {
            workspace_id: "w".into()
        }
    );
    assert!(cut[2].last && !cut[1].last);

    // A budget of one holds only the `+N more` row; none holds nothing.
    assert_eq!(
        summary(&fit_children(rows_of(2), "w", 1)),
        ["0:+2 more:Unknown"]
    );
    assert!(fit_children(rows_of(2), "w", 0).is_empty());
}

#[test]
fn entry_children_are_empty_while_the_setting_is_off_and_fit_the_body_when_on() {
    let mut config = crate::chrome::ClientShellConfig::from_config(
        &crate::config::Config::default(),
        None,
        None,
        std::path::PathBuf::new(),
    );
    let tabs = (0..6)
        .map(|index| tab("w", &format!("t{index}"), AgentStatus::Idle))
        .collect::<Vec<_>>();
    let snap = snapshot(vec![workspace("w", "t0")], tabs, Vec::new());
    let ws = &snap.workspaces[0];
    assert!(entry_children(&config, &snap, ws, 2, 20).is_empty());
    config.workspace_tab_rows = true;
    assert_eq!(entry_children(&config, &snap, ws, 2, 20).len(), 6);
    assert_eq!(entry_height(&config, &snap, ws, 2, 20).0, 8);
    let (height, capped) = entry_height(&config, &snap, ws, 2, 5);
    assert_eq!(height, 5, "the entry fills the body exactly");
    assert_eq!(capped.last().unwrap().label, "+4 more");
}

/// The lines `children` draw under `entry` in a 20-wide area.
fn draw_lines(children: &[ChildRow], entry: WorkspaceEntry, rail: bool) -> Vec<String> {
    let mut config = crate::chrome::ClientShellConfig::from_config(
        &crate::config::Config::default(),
        None,
        None,
        std::path::PathBuf::new(),
    );
    config.status_indicators = crate::config::StatusIndicatorStyle::Dots;
    let height = children.len() as u16;
    let mut buffer = Buffer::empty(Rect::new(0, 0, 20, height + 1));
    let own = Rect::new(0, 0, 20, 1);
    let mut hits = ShellHitMap::default();
    let area = ChildArea {
        draw: own,
        hit: own,
        entry: &entry,
        endpoint_id: &ClientEndpointId::Local,
        dim: false,
        rail,
        highlight: None,
    };
    draw_children(&mut buffer, &mut hits, children, area, &config);
    assert_eq!(hits.extra.workspace_children.len(), children.len());
    (1..=height)
        .map(|y| {
            (0..20)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

#[test]
fn children_draw_tree_connectors_and_nest_under_an_indented_worktree() {
    let web = tab("w", "web", AgentStatus::Working);
    let api = tab("w", "api", AgentStatus::Unknown);
    let snap = snapshot(
        vec![workspace("w", "web")],
        vec![web.clone(), api],
        vec![
            agent(&web, "p1", AgentStatus::Idle),
            agent(&web, "p2", AgentStatus::Working),
        ],
    );
    let rows = fit_children(child_rows(&snap, &snap.workspaces[0]), "w", 10);
    let top = WorkspaceEntry {
        index: 0,
        indented: false,
        last_child: false,
    };
    assert_eq!(
        draw_lines(&rows, top, false),
        ["   ├ ● web", "   │ ├ ○ n-p1", "   │ └ ● n-p2", "   └ · api"]
    );
    let nested = WorkspaceEntry {
        index: 0,
        indented: true,
        last_child: false,
    };
    assert_eq!(
        draw_lines(&rows, nested, false),
        [
            "   │    ├ ● web",
            "   │    │ ├ ○ n-p1",
            "   │    │ └ ● n-p2",
            "   │    └ · api"
        ]
    );
}
