//! Space folds and worker popups: header presses act through popups, and
//! opening a worker never changes a fold.
use super::agent_fixtures::{header, local_folds, workspace_of};
use super::worker_popup::{multi, opened, press, single};
use super::*;
use crate::chrome::snapshot::ClientEndpointId;
use crate::input::KeybindAction as A;

#[rustfmt::skip]
fn single_focused() -> App {
    let mut app = single();
    app.focused = Some("t3".into());
    app.refresh_projection();
    draw_to(&mut app, 120, 40);
    app
}

#[rustfmt::skip]
#[tokio::test]
async fn a_worker_popup_lets_a_header_press_through_then_toggles() {
    let mut app = single_focused();
    let space = workspace_of(&app, "S");
    app.open_worker_popup("t5".into());
    draw_to(&mut app, 120, 40);
    let rect = header(&app, &space);
    press(&mut app, rect);
    assert!(app.popup.is_none());
    assert_eq!(local_folds(&app), [space]);

    let mut app = multi();
    app.focused = Some("t1".into());
    app.refresh_projection();
    draw_to(&mut app, 120, 40);
    app.open_worker_popup("host-a/t5".into());
    draw_to(&mut app, 120, 40);
    let (rect, endpoint, space) = app.hit_map.extra.endpoint_agent_space_headers[1].clone();
    press(&mut app, rect);
    assert!(app.popup.is_none());
    assert!(app.shell_state.remote_collapsed_agent_spaces[&endpoint].contains(&space));
}

#[rustfmt::skip]
#[tokio::test]
async fn next_agent_steps_past_a_folded_workers_space_and_other_openings_preserve_the_fold() {
    let mut app = single_focused();
    let space = workspace_of(&app, "S");
    app.toggle_collapsed_agent_space(&ClientEndpointId::Local, space.clone());
    app.on_action(A::NextAgent, 120);
    assert_eq!(local_folds(&app), std::slice::from_ref(&space));
    assert_eq!(opened(&app), None, "a folded worker is not a target");

    use crate::chrome::render::ClientMobileTarget;
    use crate::config::AgentPanelSortConfig::{Priority, Spaces};
    for (sort, headers) in [(Spaces, false), (Priority, true), (Priority, false)] {
        let mut app = single_focused();
        app.shell.agent_panel_sort = sort;
        app.shell.agent_panel_space_headers = headers;
        let space = workspace_of(&app, "S");
        app.toggle_collapsed_agent_space(&ClientEndpointId::Local, space.clone());
        let mut opened_by_index = false;
        for index in 0..3 {
            app.on_action(A::FocusAgent(index), 120);
            opened_by_index |= opened(&app) == Some("t5");
        }
        assert!(opened_by_index, "{sort:?} headers={headers}");
        app.close_popup();
        app.mode = Mode::Navigate;
        app.on_mobile_target(&ClientMobileTarget::Agent { endpoint_id: ClientEndpointId::Local, pane_id: "t5".into(),
        });
        assert_eq!(opened(&app), Some("t5"));
        assert_eq!(local_folds(&app), std::slice::from_ref(&space), "{sort:?} headers={headers}");
    }

    let mut app = multi();
    app.focused = Some("host-a/t3".into());
    app.refresh_projection();
    draw_to(&mut app, 120, 40);
    let remote = ClientEndpointId::Remote("host-a".into());
    let (_, _, space) = app.hit_map.extra.endpoint_agent_space_headers[1].clone();
    app.toggle_collapsed_agent_space(&remote, space);
    app.shell.agent_panel_space_headers = false;
    app.refresh_projection();
    app.on_action(A::NextAgent, 120);
    assert_eq!(opened(&app), Some("host-a/t5"));
    assert_eq!(app.shell_state.remote_collapsed_agent_spaces[&remote].len(), 1);
}
