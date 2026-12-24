use super::*;
use crate::test_support::TestDir;

fn scratch() -> TestDir {
    TestDir::new("hctui-prefs")
}

fn shell_with_preferences(path: &std::path::Path) -> ClientShellConfig {
    let config = crate::config::Config::default();
    crate::chrome::ClientShellConfig::from_config(&config, None, None, std::path::PathBuf::new())
        .with_preferences_path(path.to_path_buf())
}

fn app_with_shell(shell: ClientShellConfig) -> App {
    let (accepted, _rx) = mpsc::channel(1);
    let (rpc, sub) = crate::testcore::openers(accepted);
    let watcher = Watcher::with_openers(
        rpc,
        sub,
        hc_proto::watch::WatchParams {
            traversal: Some(crate::project::agent_traversal),
            ..hc_proto::watch::WatchParams::default()
        },
    );
    let open: OpenAttach = Arc::new(|_| unreachable!("no attach in this test"));
    let config = crate::config::Config::default();
    let live = config.live_keybinds();
    App::new(watcher, open, live, shell, Arc::new(Probe::default()))
}

#[tokio::test]
async fn a_toggled_fold_persists_per_machine_and_a_fresh_app_starts_folded() {
    let root = scratch();
    let path = root.join("prefs.json");
    let mut app = app_with_shell(shell_with_preferences(&path));
    let remote = ClientEndpointId::Remote("host-a".into());
    app.toggle_collapsed_agent_space(&ClientEndpointId::Local, "space:1:S".into());
    app.toggle_collapsed_agent_space(&remote, "space:1:S".into());
    app.toggle_collapsed_agent_space(&remote, "space:1:U".into());
    // A second toggle unfolds and is remembered too.
    app.toggle_collapsed_agent_space(&remote, "space:1:U".into());
    let saved = crate::preferences::load(&path).expect("a toggle writes the file");
    assert_eq!(saved.collapsed_agent_spaces, ["space:1:S"]);
    assert_eq!(saved.remote_collapsed_agent_spaces.len(), 1);
    assert_eq!(
        saved.remote_collapsed_agent_spaces[0].collapsed_groups,
        ["space:1:S"]
    );

    let restarted = app_with_shell(shell_with_preferences(&path));
    assert!(
        restarted
            .shell_state
            .collapsed_agent_spaces
            .contains("space:1:S")
    );
    assert!(restarted.shell_state.remote_collapsed_agent_spaces[&remote].contains("space:1:S"));
    assert!(!restarted.shell_state.remote_collapsed_agent_spaces[&remote].contains("space:1:U"));
    // The sidebar's own group folds are a separate set.
    assert!(restarted.shell_state.collapsed_groups.is_empty());

    let other = app_with_shell(shell_with_preferences(&root.join("other.json")));
    assert!(other.shell_state.collapsed_agent_spaces.is_empty());
}

#[tokio::test]
async fn agent_panel_sort_defaults_to_spaces() {
    assert_eq!(
        app().shell.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Spaces
    );
}

#[tokio::test]
async fn plain_drag_selection_toggle_persists_per_endpoint() {
    let root = scratch();
    let path = root.join("prefs.json");
    let mut app = app_with_shell(shell_with_preferences(&path));
    app.shell.select_reporting_panes = true;
    app.select_reporting_panes_manual = true;
    app.persist_chrome_preferences();
    let saved = crate::preferences::load(&path).expect("toggle writes the file");
    assert_eq!(saved.select_reporting_panes, Some(true));

    let restarted = app_with_shell(shell_with_preferences(&path));
    assert!(restarted.shell.select_reporting_panes);
    assert!(restarted.select_reporting_panes_manual);
}

#[tokio::test]
async fn clicked_sort_persists_and_a_fresh_app_remembers_it() {
    let root = scratch();
    let path = root.join("prefs.json");
    let mut app = app_with_shell(shell_with_preferences(&path));
    app.flip_agent_sort();
    assert_eq!(
        app.shell.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Priority
    );
    let saved = crate::preferences::load(&path).expect("click writes the file");
    assert_eq!(
        saved.agent_panel_sort,
        Some(crate::config::AgentPanelSortConfig::Priority)
    );

    // A new App on the same endpoint starts with the clicked order and
    // treats it as a manual choice.
    let restarted = app_with_shell(shell_with_preferences(&path));
    assert_eq!(
        restarted.shell.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Priority
    );
    assert!(restarted.agent_panel_sort_manual);

    // A different endpoint's file is untouched: it starts at the default.
    let other = app_with_shell(shell_with_preferences(&root.join("other.json")));
    assert_eq!(
        other.shell.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Spaces
    );
    assert!(!other.agent_panel_sort_manual);
}

#[tokio::test]
async fn a_saved_choice_wins_over_the_config_at_start() {
    let root = scratch();
    let path = root.join("prefs.json");
    std::fs::write(&path, r#"{"agent_panel_sort":"priority"}"#).unwrap();
    let app = app_with_shell(shell_with_preferences(&path));
    assert_eq!(
        app.shell.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Priority
    );
    assert!(app.agent_panel_sort_manual);
}

#[tokio::test]
async fn malformed_or_missing_preferences_fall_back_to_config() {
    let root = scratch();
    let path = root.join("prefs.json");
    std::fs::write(&path, "not json {").unwrap();
    let app = app_with_shell(shell_with_preferences(&path));
    assert_eq!(
        app.shell.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Spaces
    );
    let missing = app_with_shell(shell_with_preferences(&root.join("missing.json")));
    assert_eq!(
        missing.shell.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Spaces
    );
}

#[tokio::test]
async fn sidebar_toggle_persists_the_collapsed_choice() {
    let root = scratch();
    let path = root.join("prefs.json");
    let mut app = app_with_shell(shell_with_preferences(&path));
    app.on_action(crate::input::KeybindAction::ToggleSidebar, 120);
    assert!(app.shell_state.sidebar_collapsed);
    assert!(app.sidebar_collapsed_manual);
    let saved = crate::preferences::load(&path).expect("toggle writes the file");
    assert_eq!(saved.sidebar_collapsed, Some(true));

    let restarted = app_with_shell(shell_with_preferences(&path));
    assert!(restarted.shell_state.sidebar_collapsed);
    assert!(restarted.sidebar_collapsed_manual);
}

#[tokio::test]
async fn sidebar_width_drag_persists_on_release() {
    let root = scratch();
    let path = root.join("prefs.json");
    let mut app = app_with_shell(shell_with_preferences(&path));
    app.chrome_drag = Some(super::super::mouse::ChromeDrag::SidebarWidth);
    app.set_sidebar_width_from_column(29);
    app.mouse_release((30, 5));
    assert_eq!(app.sidebar_width, 30);
    let saved = crate::preferences::load(&path).expect("release writes the file");
    assert_eq!(saved.sidebar_width, Some(30));

    let restarted = app_with_shell(shell_with_preferences(&path));
    assert_eq!(restarted.sidebar_width, 30);
    assert!(restarted.sidebar_width_manual);
}

#[tokio::test]
async fn group_collapse_persists() {
    let root = scratch();
    let path = root.join("prefs.json");
    let mut app = app_with_shell(shell_with_preferences(&path));
    app.toggle_collapsed_group(
        &crate::chrome::snapshot::ClientEndpointId::Local,
        "acme-shop".to_owned(),
    );
    let saved = crate::preferences::load(&path).expect("collapse writes the file");
    assert_eq!(saved.collapsed_groups, vec!["acme-shop".to_owned()]);

    let restarted = app_with_shell(shell_with_preferences(&path));
    assert!(restarted.shell_state.collapsed_groups.contains("acme-shop"));
}

#[tokio::test]
async fn reload_keeps_the_remembered_sort_over_a_new_config_value() {
    let root = scratch();
    let path = root.join("prefs.json");
    std::fs::write(&path, r#"{"agent_panel_sort":"spaces"}"#).unwrap();
    let mut app = app_with_shell(shell_with_preferences(&path));
    assert_eq!(
        app.shell.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Spaces
    );
    // The config on disk now says priority; a reload keeps the remembered
    // manual choice instead of applying the file.
    let config_path = root.join("config.toml");
    std::fs::write(&config_path, "[ui]\nagent_panel_sort='priority'\n").unwrap();
    app.shell.local_config_path = config_path;
    app.on_action(crate::input::KeybindAction::ReloadConfig, 120);
    assert_eq!(
        app.shell.agent_panel_sort,
        crate::config::AgentPanelSortConfig::Spaces
    );
}

#[tokio::test]
async fn a_fold_is_saved_by_space_name_until_the_switcher_shows_all_spaces() {
    use super::agent_fixtures::{fold_key_of, single};
    use crate::input::KeybindAction as A;
    let root = scratch();
    let path = root.join("prefs.json");
    let mut app = single();
    app.shell.preferences_path = Some(path.clone());
    let space = fold_key_of(&app, "S");
    assert_eq!(space, "S", "a fold is keyed by the space's name");
    app.toggle_collapsed_agent_space(&ClientEndpointId::Local, space.clone());
    let saved = || {
        crate::preferences::load(&path)
            .expect("the folds are saved")
            .collapsed_agent_spaces
    };
    assert_eq!(saved(), [space]);
    // Agent navigation steps past a folded space and leaves the fold alone.
    app.on_action(A::NextAgent, 120);
    assert_eq!(saved().len(), 1);
    app.on_mobile_target(&crate::chrome::render::ClientMobileTarget::ShowAllAgentSpaces);
    assert!(
        saved().is_empty(),
        "the file no longer lists the space the switcher unfolded"
    );
}
