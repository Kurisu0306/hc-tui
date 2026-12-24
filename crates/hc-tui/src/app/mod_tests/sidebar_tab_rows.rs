//! hc-tui only: `[ui] workspace_tab_rows` lists each workspace's tabs, and
//! the agents of a tab holding two or more, under the workspace's own rows
//! in the expanded sidebar.
use super::agent_fixtures::workspace_of;
use super::endpoint_nav::{app_multi, pending_attach, remote};
use super::*;
use crate::chrome::sidebar_tab_rows::WorkspaceChild;
use crate::sidebar::fixture::{agent, machine, term};
use hc_proto::terminal::Terminal;
use ratatui::layout::Rect;

pub(super) fn tabbed(address: &str, space: &str, tab: &str, status: Option<&str>) -> Terminal {
    let mut t = match status {
        Some(word) => agent(address, word),
        None => term(address),
    };
    t.name = Some(format!(
        "n-{}",
        address.rsplit('/').next().unwrap_or(address)
    ));
    t.labels.insert("herdr.space".into(), space.into());
    t.labels.insert("herdr.tab".into(), tab.into());
    t
}

/// Local `shop` (tabs `api`, `web` with two agents) and `docs` (one plain
/// tab); host-a `srv` (tabs `build`, `logs`, and an agent-less `shell`).
pub(super) fn tab_rows_app(enabled: bool) -> App {
    tab_rows_app_with(enabled, None)
}

/// `tab_rows_app` with `shop` on Git `branch`, which adds its branch line.
fn tab_rows_app_with(enabled: bool, branch: Option<&str>) -> App {
    let mut lead = tabbed("t1", "shop", "api", Some("working"));
    lead.repository = branch.map(|branch| hc_proto::terminal::RepositoryFacts {
        core_id: "id-local".into(),
        cwd: "/home/user/proj".into(),
        state: "ready".into(),
        auto_label: None,
        checkout: None,
        branch: Some(branch.into()),
        ahead_behind: None,
    });
    let mut app = app_multi(
        vec![
            lead,
            tabbed("t2", "shop", "web", Some("idle")),
            tabbed("t3", "shop", "web", Some("blocked")),
            tabbed("t4", "docs", "main", None),
            tabbed("host-a/r1", "srv", "build", Some("working")),
            tabbed("host-a/r2", "srv", "logs", Some("done")),
            tabbed("host-a/r3", "srv", "shell", None),
        ],
        vec![machine("host-a", "connected")],
    );
    pending_attach(&mut app);
    app.shell.status_indicators = crate::config::StatusIndicatorStyle::Symbols;
    app.shell.workspace_tab_rows = enabled;
    app.focused = Some("t1".into());
    app.refresh_projection();
    app
}

fn sidebar_lines(app: &mut App) -> Vec<String> {
    sidebar_lines_at(app, 32)
}

fn sidebar_lines_at(app: &mut App, rows: u16) -> Vec<String> {
    let backend = draw_to(app, 100, rows);
    screen_lines(&backend)
        .into_iter()
        .map(|line| {
            line.chars()
                .take(26)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

/// The child hit for `target` on `endpoint`, from the last frame.
pub(super) fn child_hit(app: &App, endpoint: &ClientEndpointId, target: &WorkspaceChild) -> Rect {
    app.hit_map
        .extra
        .workspace_children
        .iter()
        .find(|(_, ep, child)| ep == endpoint && child == target)
        .unwrap_or_else(|| panic!("no child row {target:?}"))
        .0
}

fn tab_id_of(app: &App, endpoint: &ClientEndpointId, label: &str) -> (String, String) {
    let snapshot = app
        .projection
        .endpoints
        .iter()
        .find(|e| &e.endpoint_id == endpoint)
        .and_then(|e| e.snapshot.as_deref())
        .unwrap();
    let tab = snapshot.tabs.iter().find(|t| t.label == label).unwrap();
    (tab.workspace_id.clone(), tab.tab_id.clone())
}

#[tokio::test]
async fn setting_off_keeps_the_machines_tree_unchanged() {
    let mut app = tab_rows_app(false);
    let lines = sidebar_lines(&mut app);
    assert_eq!(lines[2..2 + BASELINE.len()], BASELINE);
    assert!(app.hit_map.extra.workspace_children.is_empty());
}

/// The machines tree before `workspace_tab_rows` existed, captured from the
/// unchanged renderer.
const BASELINE: [&str; 6] = [
    " ▾ Local                 │",
    "   × shop                │",
    "   · docs                │",
    " ▾ host-a               ●│",
    "   ◐ srv                 │",
    "                         │",
];

#[tokio::test]
async fn setting_on_lists_tabs_and_agents_under_each_workspace() {
    let mut app = tab_rows_app(true);
    let lines = sidebar_lines(&mut app);
    assert_eq!(
        lines[2..15],
        [
            " ▾ Local                 │",
            "   × shop                │",
            "     ├ ◐ api             │",
            "     └ × web             │",
            "       ├ ○ n-t2          │",
            "       └ × n-t3          │",
            "   · docs                │",
            " ▾ host-a               ●│",
            "   ◐ srv                 │",
            "     ├ ◐ build           │",
            "     ├ ○ logs            │",
            "     └ · shell           │",
            "                         │",
        ]
    );
    // The workspace hit stays on the workspace's own row.
    let shop = app
        .hit_map
        .workspaces
        .iter()
        .find(|hit| hit.workspace_id == workspace_of(&app, "shop"))
        .unwrap();
    assert_eq!((shop.rect.y, shop.rect.height), (3, 1));
    assert_eq!(app.hit_map.extra.workspace_children.len(), 7);
}

#[tokio::test]
async fn children_follow_the_branch_line() {
    let mut app = tab_rows_app_with(true, Some("main"));
    let lines = sidebar_lines(&mut app);
    assert_eq!(
        lines[3..9],
        [
            "   × shop                │",
            "     main                │",
            "     ├ ◐ api             │",
            "     └ × web             │",
            "       ├ ○ n-t2          │",
            "       └ × n-t3          │",
        ]
    );
}

#[tokio::test]
async fn child_rows_that_overflow_the_body_scroll_the_list() {
    // At this height the five machine and workspace rows fit the body, but
    // not with the seven child rows under them.
    const ROWS: u16 = 20;
    let mut off = tab_rows_app(false);
    let lines = sidebar_lines_at(&mut off, ROWS);
    assert_eq!(off.hit_map.workspace_max_scroll, 0, "{lines:#?}");
    let mut app = tab_rows_app(true);
    let lines = sidebar_lines_at(&mut app, ROWS);
    let max = app.hit_map.workspace_max_scroll;
    assert!(max > 0, "{lines:#?}");
    let shown = |lines: &[String], text: &str| lines.iter().any(|line| line.contains(text));
    // The wheel scrolls to the top, where shop's children show and srv's
    // last child row is cut off ...
    for _ in 0..max {
        wheel(&mut app, input::MouseEventKind::ScrollUp);
    }
    let lines = sidebar_lines_at(&mut app, ROWS);
    assert!(shown(&lines, "▾ Local"), "{lines:#?}");
    assert!(shown(&lines, "└ × n-t3"), "{lines:#?}");
    assert!(!shown(&lines, "└ · shell"), "{lines:#?}");
    // ... and back down to the end, where it shows and Local is gone.
    for _ in 0..max {
        wheel(&mut app, input::MouseEventKind::ScrollDown);
    }
    let lines = sidebar_lines_at(&mut app, ROWS);
    assert!(shown(&lines, "└ · shell"), "{lines:#?}");
    assert!(!shown(&lines, "▾ Local"), "{lines:#?}");
}

/// One wheel step over the machines list body.
fn wheel(app: &mut App, kind: input::MouseEventKind) {
    let body = app.hit_map.workspace_body;
    app.on_input(
        input::UiEvent::Mouse(input::MouseInput {
            kind,
            col: body.x + 1,
            row: body.y,
            mods: hc_vt::Mods::NONE,
            sgr_position: None,
        }),
        120,
    );
}

#[tokio::test]
async fn clicking_a_remote_tab_row_focuses_that_tabs_pane() {
    let mut app = tab_rows_app(true);
    draw_to(&mut app, 100, 32);
    let host = remote("host-a");
    let (workspace_id, tab_id) = tab_id_of(&app, &host, "logs");
    let rect = child_hit(
        &app,
        &host,
        &WorkspaceChild::Tab {
            workspace_id,
            tab_id,
        },
    );
    super::agent_fixtures::press(&mut app, rect);
    assert_eq!(app.focused.as_deref(), Some("host-a/r2"));
    assert_eq!(app.projection.active_endpoint_id, host);
}

#[tokio::test]
async fn clicking_an_agent_row_focuses_that_pane() {
    let mut app = tab_rows_app(true);
    draw_to(&mut app, 100, 32);
    let rect = child_hit(
        &app,
        &ClientEndpointId::Local,
        &WorkspaceChild::Agent {
            pane_id: "t3".into(),
        },
    );
    super::agent_fixtures::press(&mut app, rect);
    assert_eq!(app.focused.as_deref(), Some("t3"));
}

#[tokio::test]
async fn a_cut_list_ends_with_more_which_focuses_the_workspace() {
    let mut app = tab_rows_app(true);
    app.focused = Some("t4".into());
    app.refresh_projection();
    // Fourteen rows leave a four-row body, and an entry gets one row less,
    // kept for a machine heading. Scrolled to `shop`, its own row and two
    // more fit, so its last three children fold into `+3 more`.
    app.shell_state.workspace_scroll = 1;
    let lines = sidebar_lines_at(&mut app, 14);
    assert_eq!(
        lines[2..5],
        [
            "   × shop               ▕│",
            "     ├ ◐ api            ▕│",
            "     └ +3 more          ▕│",
        ]
    );
    let shop = workspace_of(&app, "shop");
    let more = WorkspaceChild::More { workspace_id: shop };
    let rect = child_hit(&app, &ClientEndpointId::Local, &more);
    assert_eq!(rect.y, 4, "the row stays inside the body");
    super::agent_fixtures::press(&mut app, rect);
    assert_eq!(app.focused.as_deref(), Some("t1"));
}

#[tokio::test]
async fn the_single_machine_spaces_tree_lists_tabs_too() {
    let mut app = app_with_tabs(&[("t1", "shop", "api"), ("t2", "shop", "web")]);
    pending_attach(&mut app);
    app.shell.workspace_tab_rows = true;
    app.focused = Some("t1".into());
    app.refresh_projection();
    let lines = sidebar_lines(&mut app);
    assert_eq!(
        lines[2..5],
        [
            " · shop                  │",
            "   ├ · api               │",
            "   └ · web               │",
        ]
    );
    let shop = workspace_of(&app, "shop");
    let (_, tab_id) = tab_id_of(&app, &ClientEndpointId::Local, "web");
    let web = WorkspaceChild::Tab {
        workspace_id: shop,
        tab_id,
    };
    let rect = child_hit(&app, &ClientEndpointId::Local, &web);
    super::agent_fixtures::press(&mut app, rect);
    assert_eq!(app.focused.as_deref(), Some("t2"));
}

#[tokio::test]
async fn child_rows_dim_with_their_workspace_on_a_machine_that_is_not_online() {
    let mut app = app_multi(
        vec![
            tabbed("t1", "shop", "api", Some("working")),
            tabbed("host-a/r1", "srv", "build", Some("working")),
            tabbed("host-a/r2", "srv", "logs", Some("done")),
        ],
        vec![machine("host-a", "unreachable")],
    );
    pending_attach(&mut app);
    app.shell.workspace_tab_rows = true;
    app.focused = Some("t1".into());
    app.refresh_projection();
    let backend = draw_to(&mut app, 100, 32);
    let host = remote("host-a");
    let rows = app
        .hit_map
        .extra
        .workspace_children
        .iter()
        .filter(|(_, endpoint, _)| endpoint == &host)
        .map(|(rect, _, _)| *rect)
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 2);
    for rect in rows {
        let cell = &backend.buffer()[(rect.x + 7, rect.y)];
        assert!(cell.modifier.contains(ratatui::style::Modifier::DIM));
    }
}
