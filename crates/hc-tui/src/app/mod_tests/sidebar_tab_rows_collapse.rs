//! hc-tui only: tab rows follow their machine section. A collapsed machine
//! hides them, the other machine keeps its own, and a click on a row lands on
//! the machine that row sits under.
use super::endpoint_nav::remote;
use super::sidebar_tab_rows::{child_hit, tab_rows_app};
use super::*;
use crate::chrome::sidebar_tab_rows::WorkspaceChild;

fn rows_of(app: &App, endpoint: &ClientEndpointId) -> usize {
    app.hit_map
        .extra
        .workspace_children
        .iter()
        .filter(|(_, ep, _)| ep == endpoint)
        .count()
}

#[tokio::test]
async fn a_collapsed_machine_hides_its_tab_rows_and_keeps_the_others() {
    let mut app = tab_rows_app(true);
    let host = remote("host-a");
    let local = ClientEndpointId::Local;
    draw_to(&mut app, 100, 32);
    let local_rows = rows_of(&app, &local);
    assert!(local_rows > 0);
    assert!(rows_of(&app, &host) > 0);

    app.shell_state.collapsed_endpoints.insert(host.clone());
    draw_to(&mut app, 100, 32);
    assert_eq!(rows_of(&app, &host), 0, "host-a is folded");
    assert_eq!(rows_of(&app, &local), local_rows, "local is unaffected");

    app.shell_state.collapsed_endpoints.insert(local.clone());
    draw_to(&mut app, 100, 32);
    assert_eq!(rows_of(&app, &local), 0);

    app.shell_state.collapsed_endpoints.remove(&host);
    draw_to(&mut app, 100, 32);
    assert!(rows_of(&app, &host) > 0, "host-a opens again");
    assert_eq!(rows_of(&app, &local), 0, "local stays folded");
}

#[tokio::test]
async fn tab_row_clicks_after_a_fold_land_on_the_right_machine() {
    let mut app = tab_rows_app(true);
    let host = remote("host-a");
    let local = ClientEndpointId::Local;
    app.shell_state.collapsed_endpoints.insert(local.clone());
    draw_to(&mut app, 100, 32);
    let tab = app
        .hit_map
        .extra
        .workspace_children
        .iter()
        .find_map(|(_, ep, child)| match child {
            WorkspaceChild::Tab { .. } if ep == &host => Some(child.clone()),
            _ => None,
        })
        .expect("a host-a tab row");
    let rect = child_hit(&app, &host, &tab);
    super::agent_fixtures::press(&mut app, rect);
    assert_eq!(app.projection.active_endpoint_id, host);
    assert!(
        app.focused
            .as_deref()
            .is_some_and(|p| p.starts_with("host-a/"))
    );
}
