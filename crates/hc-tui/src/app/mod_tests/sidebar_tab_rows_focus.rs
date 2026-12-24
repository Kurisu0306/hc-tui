//! hc-tui only: with `[ui] workspace_tab_rows` on, the focus background of
//! the workspace the user is in moves from the workspace row to the child
//! row of the focused place — the focused pane's agent row when its tab lists
//! agents, else the active tab's row.
use super::sidebar_tab_rows::{child_hit, tab_rows_app};
use super::*;
use crate::chrome::sidebar_tab_rows::WorkspaceChild;
use ratatui::style::Modifier;

/// The machines tree rows of `tab_rows_app(true)` (see its line capture).
const SHOP: u16 = 3;
const API: u16 = 4;
const WEB: u16 = 5;
const N_T3: u16 = 7;
const DOCS: u16 = 8;
const SRV: u16 = 10;
const BUILD: u16 = 11;

/// The columns of sidebar row `y` drawn with the focus background.
fn focus_cells(app: &mut App, y: u16) -> Vec<u16> {
    let backend = draw_to(app, 100, 32);
    let fill = app.shell.palette.active_row_bg;
    (0..26)
        .filter(|&x| backend.buffer()[(x, y)].bg == fill)
        .collect()
}

/// The rows among `ys` that carry the focus background anywhere.
fn filled_rows(app: &mut App, ys: &[u16]) -> Vec<u16> {
    ys.iter()
        .copied()
        .filter(|&y| !focus_cells(app, y).is_empty())
        .collect()
}

fn focus(app: &mut App, pane: &str) {
    app.focused = Some(pane.into());
    app.refresh_projection();
}

const ALL: [u16; 7] = [SHOP, API, WEB, N_T3, DOCS, SRV, BUILD];

#[tokio::test]
async fn the_active_tab_row_takes_the_highlight_from_its_workspace() {
    // The highlight the workspace row had with the setting off.
    let mut off = tab_rows_app(false);
    let workspace_fill = focus_cells(&mut off, SHOP);
    assert!(!workspace_fill.is_empty());

    let mut app = tab_rows_app(true);
    // `t1` is the only agent of tab `api`: that tab's row is the place.
    assert_eq!(filled_rows(&mut app, &ALL), [API]);
    assert_eq!(focus_cells(&mut app, API), workspace_fill, "same width");
    // The workspace row keeps its bold name without the background.
    let backend = draw_to(&mut app, 100, 32);
    let name = &backend.buffer()[(5, SHOP)];
    assert_eq!(name.symbol(), "s");
    assert!(name.modifier.contains(Modifier::BOLD));
    // Another machine's active tab stays bold without a background.
    let build = &backend.buffer()[(9, BUILD)];
    assert_eq!(build.symbol(), "b");
    assert!(build.modifier.contains(Modifier::BOLD));
}

#[tokio::test]
async fn the_focused_agent_row_takes_it_when_its_tab_lists_agents() {
    let mut app = tab_rows_app(true);
    focus(&mut app, "t3");
    assert_eq!(filled_rows(&mut app, &ALL), [N_T3]);
    // Clicking another child moves it: here agent `t2`'s row.
    draw_to(&mut app, 100, 32);
    let rect = child_hit(
        &app,
        &ClientEndpointId::Local,
        &WorkspaceChild::Agent {
            pane_id: "t2".into(),
        },
    );
    super::agent_fixtures::press(&mut app, rect);
    assert_eq!(app.focused.as_deref(), Some("t2"));
    assert_eq!(filled_rows(&mut app, &[SHOP, WEB, 6, N_T3]), [6]);
    // A focus change by any other path follows too.
    focus(&mut app, "t1");
    assert_eq!(filled_rows(&mut app, &ALL), [API]);
}

#[tokio::test]
async fn off_or_without_children_the_workspace_row_keeps_it() {
    let mut off = tab_rows_app(false);
    // Off: the tree is `Local`, `shop`, `docs`, `host-a`, `srv`.
    assert_eq!(filled_rows(&mut off, &[3, 4, 5, 6]), [3]);
    // On, but `docs` (one plain tab) shows no child rows.
    let mut app = tab_rows_app(true);
    focus(&mut app, "t4");
    assert_eq!(filled_rows(&mut app, &ALL), [DOCS]);
}

#[tokio::test]
async fn the_single_machine_spaces_tree_moves_it_too() {
    let mut app = app_with_tabs(&[("t1", "shop", "api"), ("t2", "shop", "web")]);
    super::endpoint_nav::pending_attach(&mut app);
    app.focused = Some("t2".into());
    app.refresh_projection();
    // Off: the `shop` row (y 2) carries it.
    assert_eq!(filled_rows(&mut app, &[2, 3, 4]), [2]);
    let workspace_fill = focus_cells(&mut app, 2);
    app.shell.workspace_tab_rows = true;
    // On: the active tab `web` (y 4) does, as wide as the workspace's was.
    assert_eq!(filled_rows(&mut app, &[2, 3, 4]), [4]);
    assert_eq!(focus_cells(&mut app, 4), workspace_fill);
}
