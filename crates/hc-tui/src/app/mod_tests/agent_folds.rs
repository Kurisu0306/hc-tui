//! Folding space groups in the grouped agents panel: the control on a
//! header toggles its space and the rest of the header does nothing, folds
//! are remembered per machine by space name, and agent navigation steps
//! past folded agents. Also the chip filter and the tree sidebar's folds.
use super::agent_fixtures::{
    fold_key_of, grouped_app, header, local_folds, multi, press, rows, single, spaced,
};
use super::*;
use crate::chrome::render::ClientMobileTarget;
use crate::chrome::snapshot::ClientEndpointId;
use crate::input::KeybindAction as A;
use crate::sidebar::fixture::machine;
use ratatui::layout::Rect;

// ---- the click --------------------------------------------------------------

#[tokio::test]
async fn a_fold_control_click_folds_its_space_and_a_second_unfolds_it() {
    let mut app = single();
    let space = fold_key_of(&app, "S");
    assert_eq!(rows(&app), ["t3", "t5", "t9"]);
    let rect = header(&app, &space);
    press(&mut app, rect);
    assert_eq!(local_folds(&app), std::slice::from_ref(&space));
    draw_to(&mut app, 120, 40);
    assert_eq!(rows(&app), ["t9"], "S keeps only its header");
    let rect = header(&app, &space);
    press(&mut app, rect);
    assert!(local_folds(&app).is_empty());
    draw_to(&mut app, 120, 40);
    assert_eq!(rows(&app), ["t3", "t5", "t9"]);
    assert_eq!(app.focused.as_deref(), Some("t3"), "focus never moves");
}

#[tokio::test]
async fn the_rest_of_a_header_and_the_blank_line_above_it_toggle_nothing() {
    let mut app = single();
    let other = fold_key_of(&app, "U");
    let control = header(&app, &other);
    assert!(control.y > 0 && control.x > 2);
    // The header's name, left of the control.
    press(&mut app, Rect::new(1, control.y, 1, 1));
    press(&mut app, Rect::new(control.x - 1, control.y, 1, 1));
    // The gap line above the header.
    press(&mut app, Rect::new(control.x, control.y - 1, 1, 1));
    assert!(local_folds(&app).is_empty(), "only the control folds");
    assert_eq!(app.focused.as_deref(), Some("t3"), "and nothing else acts");
    press(&mut app, control);
    assert_eq!(local_folds(&app), [other]);
}

#[tokio::test]
async fn a_folded_header_counts_its_agents_and_an_open_one_draws_a_down_chevron() {
    let mut app = single();
    let space = fold_key_of(&app, "S");
    let rect = header(&app, &space);
    app.toggle_collapsed_agent_space(&ClientEndpointId::Local, space);
    let screen = screen_lines(&draw_to(&mut app, 120, 40));
    let sidebar = |y: usize| {
        screen[y]
            .chars()
            .take(app.sidebar_width as usize - 1)
            .collect::<String>()
    };
    let line = sidebar(rect.y as usize);
    assert!(line.starts_with(" S"), "{line:?}");
    assert!(line.ends_with("2 ▸"), "{line:?}");
    assert!(
        (0..screen.len()).any(|y| sidebar(y).starts_with(" U") && sidebar(y).ends_with('▾')),
        "{screen:?}"
    );
}

// ---- multi-machine, through the app -------------------------------------------

#[tokio::test]
async fn folding_a_remote_space_leaves_the_same_named_local_space_open() {
    let mut app = grouped_app(
        vec![
            spaced("t1", "S", 0),
            spaced("host-a/t3", "S", 0),
            spaced("host-a/t5", "S", 1),
        ],
        vec![machine("host-a", "connected")],
    );
    app.focused = Some("t1".into());
    app.refresh_projection();
    draw_to(&mut app, 120, 40);
    let remote = ClientEndpointId::Remote("host-a".into());
    let (rect, _, _) = app.hit_map.extra.endpoint_agent_space_headers[1].clone();
    press(&mut app, rect);
    assert_eq!(
        app.shell_state.remote_collapsed_agent_spaces[&remote].len(),
        1
    );
    assert!(app.shell_state.collapsed_agent_spaces.is_empty());
    draw_to(&mut app, 120, 40);
    let shown = app
        .hit_map
        .endpoint_agents
        .iter()
        .map(|(_, _, id)| id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(shown, ["t1"], "host-a's S keeps only its header");
    assert_eq!(app.hit_map.extra.endpoint_agent_space_headers.len(), 2);
}

// ---- navigation steps past folded agents ---------------------------------------

#[tokio::test]
async fn agent_navigation_steps_past_a_folded_space_and_leaves_it_folded() {
    let mut app = single();
    let space = fold_key_of(&app, "S");
    app.toggle_collapsed_agent_space(&ClientEndpointId::Local, space.clone());
    // Focus is on the folded t3: the listed agents start over.
    app.on_action(A::NextAgent, 120);
    assert_eq!(app.focused.as_deref(), Some("t9"));
    app.on_action(A::NextAgent, 120);
    assert_eq!(
        app.focused.as_deref(),
        Some("t9"),
        "t9 is the only one listed"
    );
    app.on_action(A::PreviousAgent, 120);
    assert_eq!(app.focused.as_deref(), Some("t9"));
    assert_eq!(local_folds(&app), [space]);
}

#[tokio::test]
async fn agent_indexes_count_the_listed_agents() {
    let mut app = single();
    let space = fold_key_of(&app, "S");
    app.on_action(A::FocusAgent(2), 120);
    assert_eq!(app.focused.as_deref(), Some("t9"));
    app.toggle_collapsed_agent_space(&ClientEndpointId::Local, space.clone());
    app.focused = Some("t3".into());
    app.refresh_projection();
    app.on_action(A::FocusAgent(2), 120);
    assert_eq!(
        app.focused.as_deref(),
        Some("t3"),
        "nothing is listed third"
    );
    app.on_action(A::FocusAgent(0), 120);
    assert_eq!(app.focused.as_deref(), Some("t9"), "t9 is listed first");
    assert_eq!(local_folds(&app), [space]);
}

#[tokio::test]
async fn agent_navigation_reveals_its_target_among_folded_spaces() {
    let mut app = grouped_app(
        vec![
            spaced("t3", "S", 0),
            spaced("t5", "S", 1),
            spaced("t9", "U", 2),
            spaced("t11", "V", 3),
        ],
        vec![],
    );
    app.focused = Some("t9".into());
    app.refresh_projection();
    for label in ["S", "U"] {
        app.toggle_collapsed_agent_space(&ClientEndpointId::Local, label.into());
    }
    let _ = draw_to(&mut app, 80, 18);
    app.on_action(A::NextAgent, 80);
    let _ = draw_to(&mut app, 80, 18);
    assert_eq!(app.focused.as_deref(), Some("t11"));
    assert!(
        app.hit_map.agents.iter().any(|(_, id)| id == "t11"),
        "t11 must be revealed in the short viewport"
    );

    // S stays folded, and its agents take no step.
    app.toggle_collapsed_agent_space(&ClientEndpointId::Local, "U".into());
    app.on_action(A::PreviousAgent, 80);
    let _ = draw_to(&mut app, 80, 18);
    assert_eq!(app.focused.as_deref(), Some("t9"));
    assert!(
        app.hit_map.agents.iter().any(|(_, id)| id == "t9"),
        "t9 must be revealed in the short viewport"
    );
    assert_eq!(local_folds(&app), ["S"]);
}

#[tokio::test]
async fn the_mobile_switcher_leaves_out_folded_agents_and_offers_all_spaces() {
    let mut app = single();
    let space = fold_key_of(&app, "S");
    let listed = |app: &App| {
        crate::chrome::mobile_items::mobile_items(
            &app.projection.snapshot,
            &app.projection.endpoints,
            &app.projection.active_endpoint_id,
            &app.shell,
            None,
            80,
            app.agent_folds(),
        )
        .into_iter()
        .filter_map(|item| item.target)
        .filter_map(|target| match target {
            ClientMobileTarget::Agent { pane_id, .. } => Some(pane_id),
            ClientMobileTarget::ShowAllAgentSpaces => Some("show all".into()),
            _ => None,
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(listed(&app), ["t3", "t5", "t9"]);
    app.toggle_collapsed_agent_space(&ClientEndpointId::Local, space);
    assert_eq!(listed(&app), ["show all", "t9"]);
    app.mode = Mode::Navigate;
    app.on_mobile_target(&ClientMobileTarget::ShowAllAgentSpaces);
    assert!(local_folds(&app).is_empty());
    assert_eq!(app.mode, Mode::Navigate, "the switcher stays open");
    assert_eq!(listed(&app), ["t3", "t5", "t9"]);
}

#[tokio::test]
async fn the_endpoint_walk_steps_past_a_folded_remote_space() {
    let mut app = multi();
    let remote = ClientEndpointId::Remote("host-a".into());
    let (_, _, remote_space) = app.hit_map.extra.endpoint_agent_space_headers[1].clone();
    assert_eq!(remote_space, "S");
    app.toggle_collapsed_agent_space(&remote, remote_space);
    app.on_action(A::NextAgent, 120);
    assert_eq!(
        app.focused.as_deref(),
        Some("t1"),
        "t1 is the only one listed"
    );
    assert_eq!(
        app.shell_state.remote_collapsed_agent_spaces[&remote].len(),
        1,
        "the fold stays"
    );
    app.toggle_collapsed_agent_space(&remote, "S".into());
    app.on_action(A::NextAgent, 120);
    assert_eq!(app.focused.as_deref(), Some("host-a/t3"));
}

#[tokio::test]
async fn a_saved_fold_hides_nothing_unless_the_panel_shows_headers() {
    use crate::config::AgentPanelSortConfig::{Priority, Spaces};
    for (sort, headers) in [(Spaces, false), (Priority, true), (Priority, false)] {
        let mut app = single();
        app.shell.agent_panel_sort = sort;
        app.shell.agent_panel_space_headers = headers;
        let space = fold_key_of(&app, "S");
        app.toggle_collapsed_agent_space(&ClientEndpointId::Local, space.clone());
        let mut reached = Vec::new();
        for index in 0..3 {
            app.on_action(A::FocusAgent(index), 120);
            reached.extend(app.focused.clone());
        }
        reached.sort();
        assert_eq!(reached, ["t3", "t5", "t9"], "{sort:?} headers={headers}");
        assert_eq!(
            local_folds(&app),
            std::slice::from_ref(&space),
            "{sort:?} headers={headers}: the fold stays"
        );
    }
}

// ---- the chip filter ------------------------------------------------------------

/// The chip of `space` (`None` is `all`) on the last frame.
fn chip(app: &App, space: Option<&str>) -> Rect {
    app.hit_map
        .extra
        .agent_filter_chips
        .iter()
        .find(|(_, target)| target.as_ref().map(|filter| filter.space.as_str()) == space)
        .unwrap_or_else(|| panic!("no chip for {space:?}"))
        .0
}

#[tokio::test]
async fn a_chip_narrows_the_list_and_navigation_until_it_is_clicked_off() {
    let mut app = single();
    app.shell_state.agent_scroll = 1;
    let rect = chip(&app, Some("U"));
    press(&mut app, rect);
    assert_eq!(
        app.shell_state.agent_scroll, 0,
        "a new list starts at its top"
    );
    draw_to(&mut app, 120, 40);
    assert_eq!(rows(&app), ["t9"]);
    assert!(app.hit_map.extra.agent_space_headers.is_empty());
    app.on_action(A::NextAgent, 120);
    assert_eq!(app.focused.as_deref(), Some("t9"));
    app.on_action(A::NextAgent, 120);
    assert_eq!(
        app.focused.as_deref(),
        Some("t9"),
        "only U's agent is a target"
    );

    // The chosen chip again, or `all`, returns to every space.
    let rect = chip(&app, Some("U"));
    press(&mut app, rect);
    assert!(app.shell_state.agent_panel_filter.is_none());
    let rect = chip(&app, Some("S"));
    press(&mut app, rect);
    draw_to(&mut app, 120, 40);
    assert_eq!(rows(&app), ["t3", "t5"]);
    let rect = chip(&app, None);
    press(&mut app, rect);
    draw_to(&mut app, 120, 40);
    assert_eq!(rows(&app), ["t3", "t5", "t9"]);
}

#[tokio::test]
async fn a_filter_is_never_saved() {
    let mut app = single();
    let path = std::env::temp_dir().join(format!("hc-tui-filter-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    app.shell.preferences_path = Some(path.clone());
    let rect = chip(&app, Some("U"));
    press(&mut app, rect);
    assert!(app.shell_state.agent_panel_filter.is_some());
    assert!(!path.exists(), "choosing a chip writes nothing");
}

// ---- the tree sidebar ------------------------------------------------------------

fn tree() -> App {
    let mut app = single();
    app.shell.sidebar_tree = true;
    draw_to(&mut app, 120, 40);
    app
}

#[tokio::test]
async fn the_tree_sidebar_lists_each_space_once_with_its_agents_beneath() {
    let mut app = tree();
    let screen = screen_lines(&draw_to(&mut app, 120, 40));
    let width = app.sidebar_width as usize - 1;
    let sidebar = screen
        .iter()
        .map(|line| line.chars().take(width).collect::<String>())
        .collect::<Vec<_>>();
    assert!(sidebar[0].starts_with(" spaces"), "{:?}", sidebar[0]);
    assert!(
        !sidebar.iter().any(|line| line.contains("agents")),
        "one list, no agents panel: {sidebar:?}"
    );
    assert_eq!(
        sidebar.iter().filter(|line| line.contains(" S ")).count(),
        2,
        "S's chip and its one row: {sidebar:?}"
    );
    assert_eq!(rows(&app), ["t3", "t5", "t9"]);
    let spaces = app
        .hit_map
        .workspaces
        .iter()
        .map(|hit| hit.rect.y)
        .collect::<Vec<_>>();
    let agents = app
        .hit_map
        .agents
        .iter()
        .map(|(rect, _)| rect.y)
        .collect::<Vec<_>>();
    assert!(
        spaces[0] < agents[0] && agents[1] < spaces[1] && spaces[1] < agents[2],
        "{spaces:?} {agents:?}"
    );
}

#[tokio::test]
async fn a_tree_space_row_folds_from_its_control_and_focuses_from_the_rest() {
    let mut app = tree();
    let control = header(&app, "U");
    press(&mut app, control);
    assert_eq!(local_folds(&app), ["U"]);
    assert_eq!(
        app.focused.as_deref(),
        Some("t3"),
        "the control never focuses"
    );
    draw_to(&mut app, 120, 40);
    assert_eq!(rows(&app), ["t3", "t5"]);
    // The rest of the row is the space: a click goes there.
    let row = app.hit_map.workspaces[1].rect;
    app.on_mouse(input::MouseInput {
        kind: input::MouseEventKind::Down(input::MouseButton::Left),
        col: row.x + 1,
        row: row.y,
        mods: hc_vt::Mods::NONE,
        sgr_position: None,
    });
    app.on_mouse(input::MouseInput {
        kind: input::MouseEventKind::Up(input::MouseButton::Left),
        col: row.x + 1,
        row: row.y,
        mods: hc_vt::Mods::NONE,
        sgr_position: None,
    });
    assert_eq!(app.focused.as_deref(), Some("t9"));
    assert_eq!(local_folds(&app), ["U"], "focusing a space leaves its fold");
}

#[tokio::test]
async fn tree_navigation_follows_the_tree_and_skips_folded_spaces() {
    let mut app = tree();
    app.on_action(A::NextAgent, 120);
    assert_eq!(app.focused.as_deref(), Some("t5"));
    app.on_action(A::NextAgent, 120);
    assert_eq!(app.focused.as_deref(), Some("t9"));
    app.toggle_collapsed_agent_space(&ClientEndpointId::Local, "S".into());
    app.on_action(A::NextAgent, 120);
    assert_eq!(app.focused.as_deref(), Some("t9"));
}

// ---- the age label's clock ---------------------------------------------------------

#[tokio::test]
async fn drawn_ages_ask_for_a_frame_each_half_minute_and_nothing_once_none_is_drawn() {
    let mut terms = vec![spaced("t3", "S", 0), spaced("t9", "U", 1)];
    assert!(
        !single().hit_map.extra.agent_ages_shown,
        "no status time, no age"
    );
    for term in &mut terms {
        term.status_ms = Some(crate::chrome::agent_age::unix_ms_now());
    }
    let mut app = grouped_app(terms, vec![]);
    draw_to(&mut app, 120, 40);
    assert!(app.hit_map.extra.agent_ages_shown);
    let due = app.agent_age_refresh_at.expect("ages are on screen");
    let wait = due - Instant::now();
    assert!(
        wait <= crate::chrome::agent_age::AGENT_AGE_REFRESH_INTERVAL
            && wait > crate::chrome::agent_age::AGENT_AGE_REFRESH_INTERVAL / 2,
        "{wait:?}"
    );
    assert!(app.wake_deadline().is_some_and(|wake| wake <= due));

    // The deadline passing owes one frame, which arms the next.
    app.agent_age_refresh_at = Some(Instant::now());
    let marks = app.sched.marks();
    app.housekeeping(wake::WakeKind::Deadline, None, false, false);
    assert!(app.agent_age_refresh_at.is_none());
    assert!(
        app.sched.marks() > marks,
        "the due refresh asks for a frame"
    );
    draw_to(&mut app, 120, 40);
    assert!(app.agent_age_refresh_at.is_some());

    // A sidebar with no ages keeps no clock running.
    app.shell_state.sidebar_collapsed = true;
    draw_to(&mut app, 120, 40);
    assert!(!app.hit_map.extra.agent_ages_shown);
    assert!(app.agent_age_refresh_at.is_none());
}
