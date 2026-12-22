use super::*;
use crate::config::SpaceIdentityMarkStyle;
use crate::test_support::TestDir;

pub(super) fn load_text(text: &str) -> LoadedConfig {
    let root = TestDir::new("hctui-config-test");
    let path = root.join("config.toml");
    std::fs::write(&path, text).unwrap();
    let loaded = load(&path);
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    loaded
}

#[test]
fn known_deferred_sections_do_not_hide_unknown_root_keys() {
    let loaded = load_text(
        "bogus = true\nplugin = []\n[terminal]\ndefault_shell = 'sh'\n[ui]\nsidebar_width = 30\n",
    );
    assert_eq!(loaded.config.ui.sidebar_width, 30);
    assert_eq!(
        loaded.diagnostics,
        [
            "unknown config key bogus; ignoring key",
            "unknown config key plugin; ignoring key",
        ]
    );
}

#[test]
fn agent_panel_sort_defaults_to_priority_with_explicit_values_intact() {
    use crate::config::{AgentPanelSortConfig, UiConfig};
    assert_eq!(
        UiConfig::default().agent_panel_sort,
        AgentPanelSortConfig::Priority
    );
    // A config without the key gets the same new default.
    let loaded = load_text("[ui]\nsidebar_width = 30\n");
    assert_eq!(
        loaded.config.ui.agent_panel_sort,
        AgentPanelSortConfig::Priority
    );
    for (value, expected) in [
        ("spaces", AgentPanelSortConfig::Spaces),
        ("workspaces", AgentPanelSortConfig::Spaces),
        ("priority", AgentPanelSortConfig::Priority),
    ] {
        let loaded = load_text(&format!("[ui]\nagent_panel_sort = '{value}'\n"));
        assert_eq!(loaded.config.ui.agent_panel_sort, expected, "{value}");
    }
}

#[test]
fn agent_panel_space_headers_loads_without_unknown_key_diagnostics() {
    assert!(crate::config::UiConfig::default().agent_panel_space_headers);
    let off = load_text("[ui]\nagent_panel_space_headers = false\n");
    assert!(!off.config.ui.agent_panel_space_headers);
    assert!(off.diagnostics.is_empty(), "{:?}", off.diagnostics);
    let loaded = load_text("[ui]\nagent_panel_space_headers = true\n");
    assert!(loaded.config.ui.agent_panel_space_headers);
    assert!(
        loaded.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        loaded.diagnostics
    );
}

#[test]
fn nest_worker_terminals_parses_true_false_and_absent() {
    assert!(crate::config::UiConfig::default().nest_worker_terminals);
    for (text, expected) in [
        ("[ui]\nnest_worker_terminals = true\n", true),
        ("[ui]\nnest_worker_terminals = false\n", false),
        ("[ui]\n", true),
    ] {
        let loaded = load_text(text);
        assert_eq!(loaded.config.ui.nest_worker_terminals, expected, "{text}");
        assert!(
            loaded.diagnostics.is_empty(),
            "unexpected diagnostics for {text}: {:?}",
            loaded.diagnostics
        );
    }
}

#[test]
fn herdr_only_experimental_keys_are_accepted_and_ignored() {
    let loaded = load_text("[experimental]\npane_history = true\n");
    assert!(loaded.diagnostics.is_empty());
    assert!(!loaded.config.experimental.register_herdr_app_terminals);

    let enabled = load_text("[experimental]\nregister_herdr_app_terminals = true\n");
    assert!(enabled.diagnostics.is_empty());
    assert!(enabled.config.experimental.register_herdr_app_terminals);
}

/// `[advanced]` carries Herdr's own scrollback key and hc-tui's attach
/// history. Both default without a config, parse with one, and the legacy
/// `scrollback_lines` alias keeps a Herdr-era file working.
#[test]
fn advanced_keys_default_parse_and_alias() {
    use crate::config::{
        DEFAULT_ATTACH_HISTORY_LINES, DEFAULT_SCROLLBACK_LIMIT_BYTES, MAX_ATTACH_HISTORY_LINES,
    };
    let loaded = load_text("[ui]\nsidebar_width = 30\n");
    assert_eq!(
        loaded.config.advanced.scrollback_limit_bytes,
        DEFAULT_SCROLLBACK_LIMIT_BYTES
    );
    assert_eq!(DEFAULT_SCROLLBACK_LIMIT_BYTES, 10_000_000);
    assert_eq!(
        loaded.config.advanced.attach_history_lines,
        DEFAULT_ATTACH_HISTORY_LINES
    );
    assert_eq!(DEFAULT_ATTACH_HISTORY_LINES, 5000);
    assert_eq!(loaded.config.advanced.attach_history(), 5000);
    assert!(loaded.diagnostics.is_empty());

    let loaded =
        load_text("[advanced]\nscrollback_limit_bytes = 2000000\nattach_history_lines = 1200\n");
    assert_eq!(loaded.config.advanced.scrollback_limit_bytes, 2_000_000);
    assert_eq!(loaded.config.advanced.attach_history(), 1200);
    assert!(loaded.diagnostics.is_empty());

    let loaded = load_text("[advanced]\nscrollback_lines = 42\n");
    assert_eq!(loaded.config.advanced.scrollback_limit_bytes, 42);

    // `0` is legal and means "no history"; anything past the ceiling is
    // clamped on use rather than rejected.
    let loaded = load_text("[advanced]\nattach_history_lines = 0\n");
    assert_eq!(loaded.config.advanced.attach_history(), 0);
    let loaded = load_text(&format!(
        "[advanced]\nattach_history_lines = {}\n",
        MAX_ATTACH_HISTORY_LINES * 4
    ));
    assert_eq!(
        loaded.config.advanced.attach_history(),
        MAX_ATTACH_HISTORY_LINES
    );
}

/// `[advanced]` is consumed now, so a misspelt key is diagnosed like any
/// other modelled section — Herdr's own section has no other keys to
/// tolerate.
#[test]
fn unknown_advanced_key_is_diagnosed() {
    let loaded = load_text("[advanced]\nscrollback_limit_byte = 1\n");
    assert_eq!(
        loaded.diagnostics,
        ["unknown config key advanced.scrollback_limit_byte; ignoring key"]
    );
}

#[test]
fn unknown_section_uses_the_reference_hint_once() {
    let loaded = load_text("[toast]\ndelivery = 'system'\n");
    assert_eq!(
        loaded.diagnostics,
        ["unknown config section [toast]; did you mean [ui.toast]? ignoring section"]
    );
}

#[test]
fn displaced_bom_is_recovered_and_string_bom_is_preserved() {
    let loaded = load_text("onboarding = false\n\u{feff}[ui]\nsidebar_width = 30\n");
    assert_eq!(loaded.config.ui.sidebar_width, 30);
    assert!(loaded.diagnostics.is_empty());
    let text = "[theme]\nname = '''tokyo-\u{feff}night'''\n";
    let loaded = load_text(text);
    assert_eq!(
        loaded.config.theme.name.as_deref(),
        Some("tokyo-\u{feff}night")
    );
}

#[test]
fn machine_defaults_to_focused_and_parses_local() {
    let machines_with_command = |action: &str, command_line: &str, extra: &str| {
        let loaded = load_text(&format!(
            "[[keys.command]]\nkey = 'alt+h'\ntype = '{action}'\ncommand = '{command_line}'\n{extra}\n"
        ));
        let (live, diagnostics) = loaded.config.live_keybinds_with_diagnostics().unwrap();
        (live.keybinds.custom_commands[0].local, diagnostics)
    };
    let machines = |action: &str, extra: &str| machines_with_command(action, "x", extra);
    assert_eq!(machines("shell", ""), (false, vec![]));
    assert_eq!(machines("shell", "machine = 'focused'"), (false, vec![]));
    assert_eq!(machines("shell", "machine = 'local'"), (true, vec![]));
    assert_eq!(machines("popup", "machine = 'local'"), (true, vec![]));
    assert_eq!(machines("popup", "machine = 'focused'"), (false, vec![]));
    // A bad value, a pane, a plugin action or a persistent float keep the
    // default, with a diagnostic. The second popup case infers persistence
    // from the interactive-shell command instead of setting it explicitly.
    for (action, command_line, extra) in [
        ("shell", "x", "machine = 'elsewhere'"),
        ("popup", "x", "machine = 'local'\npersistent = true"),
        ("popup", "bash", "machine = 'local'"),
        ("pane", "x", "machine = 'local'"),
        ("plugin_action", "x", "machine = 'local'"),
    ] {
        let (local, diagnostics) = machines_with_command(action, command_line, extra);
        assert!(!local, "{action} {command_line} {extra}");
        assert!(
            diagnostics.iter().any(|d| d.contains("machine")),
            "{action} {command_line} {extra}: {diagnostics:?}"
        );
    }
}

#[test]
fn ui_popup_backdrop_and_shadow_default_on_and_parse_values() {
    use crate::config::PopupBackdrop;
    let def = load_text("");
    assert_eq!(def.config.ui.popup_backdrop, PopupBackdrop::Dim);
    assert!(def.config.ui.popup_shadow);

    let off = load_text("[ui]\npopup_backdrop = 'none'\npopup_shadow = false\n");
    assert!(off.diagnostics.is_empty(), "{:?}", off.diagnostics);
    assert_eq!(off.config.ui.popup_backdrop, PopupBackdrop::None);
    assert!(!off.config.ui.popup_shadow);

    let on = load_text("[ui]\npopup_backdrop = 'dim'\npopup_shadow = true\n");
    assert!(on.diagnostics.is_empty(), "{:?}", on.diagnostics);
    assert_eq!(on.config.ui.popup_backdrop, PopupBackdrop::Dim);
    assert!(on.config.ui.popup_shadow);
}

#[test]
fn ui_fold_options_and_keys_default_and_parse_cleanly() {
    let def = load_text("");
    assert!(def.config.ui.fold_worker_helpers);
    assert!(!def.config.ui.fold_idle_agents);
    assert!(def.config.ui.pinned_agents);
    assert!(def.config.ui.nest_worker_terminals);
    assert!(def.diagnostics.is_empty(), "{:?}", def.diagnostics);
    let (def_keys, def_key_diags) = def.config.live_keybinds_with_diagnostics().unwrap();
    assert!(def_key_diags.is_empty(), "{def_key_diags:?}");
    assert!(def_keys.keybinds.toggle_worker_helpers.bindings.is_empty());
    assert!(def_keys.keybinds.toggle_idle_agents.bindings.is_empty());
    assert!(def_keys.keybinds.toggle_pin_agent.bindings.is_empty());
    assert!(def_keys.keybinds.toggle_pinned_agents.bindings.is_empty());

    let parsed = load_text(
        "[ui]\nfold_worker_helpers = true\nfold_idle_agents = true\npinned_agents = true\n\n[keys]\ntoggle_worker_helpers = \"prefix+h\"\ntoggle_idle_agents = \"prefix+i\"\ntoggle_pin_agent = \"prefix+p\"\ntoggle_pinned_agents = \"prefix+P\"\n",
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert!(parsed.config.ui.fold_worker_helpers);
    assert!(parsed.config.ui.fold_idle_agents);
    assert!(parsed.config.ui.pinned_agents);
    let (live, key_diags) = parsed.config.live_keybinds_with_diagnostics().unwrap();
    assert!(key_diags.is_empty(), "{key_diags:?}");
    assert!(!live.keybinds.toggle_worker_helpers.bindings.is_empty());
    assert!(!live.keybinds.toggle_idle_agents.bindings.is_empty());
    assert!(!live.keybinds.toggle_pin_agent.bindings.is_empty());
    assert!(!live.keybinds.toggle_pinned_agents.bindings.is_empty());

    let disabled = load_text(
        "[ui]\nfold_worker_helpers = false\nfold_idle_agents = false\npinned_agents = false\n",
    );
    assert!(
        disabled.diagnostics.is_empty(),
        "{:?}",
        disabled.diagnostics
    );
    assert!(!disabled.config.ui.fold_worker_helpers);
    assert!(!disabled.config.ui.fold_idle_agents);
    assert!(!disabled.config.ui.pinned_agents);
}

#[test]
fn compact_sidebar_flags_default_off_and_search_bar_requires_compact() {
    let defaults = load_text("");
    assert!(
        defaults.diagnostics.is_empty(),
        "{:?}",
        defaults.diagnostics
    );
    assert!(!defaults.config.ui.compact_sidebar);
    assert!(!defaults.config.ui.sidebar_search_bar);
    let shell_default = crate::chrome::ClientShellConfig::from_config(
        &defaults.config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    assert!(!shell_default.compact_sidebar);
    assert!(!shell_default.sidebar_search_bar);
    assert!(!shell_default.compact_search_bar_enabled());

    let inert_search = load_text("[ui]\nsidebar_search_bar = true\n");
    assert!(
        inert_search.diagnostics.is_empty(),
        "{:?}",
        inert_search.diagnostics
    );
    assert!(!inert_search.config.ui.compact_sidebar);
    assert!(inert_search.config.ui.sidebar_search_bar);
    let shell_inert = crate::chrome::ClientShellConfig::from_config(
        &inert_search.config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    assert!(!shell_inert.compact_search_bar_enabled());

    let compact_only = load_text("[ui]\ncompact_sidebar = true\n");
    assert!(compact_only.config.ui.compact_sidebar);
    assert!(!compact_only.config.ui.sidebar_search_bar);
    let shell_compact = crate::chrome::ClientShellConfig::from_config(
        &compact_only.config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    assert!(shell_compact.compact_sidebar);
    assert!(!shell_compact.compact_search_bar_enabled());

    let both = load_text("[ui]\ncompact_sidebar = true\nsidebar_search_bar = true\n");
    assert!(both.diagnostics.is_empty(), "{:?}", both.diagnostics);
    assert!(both.config.ui.compact_sidebar);
    assert!(both.config.ui.sidebar_search_bar);
    let shell_both = crate::chrome::ClientShellConfig::from_config(
        &both.config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    assert!(shell_both.compact_search_bar_enabled());
}

#[test]
fn space_identity_marks_defaults_gates_on_compact_and_rejects_unknown() {
    let default_cfg = load_text("");
    assert_eq!(
        default_cfg.config.ui.space_identity_marks,
        SpaceIdentityMarkStyle::None
    );
    let default_shell = crate::chrome::ClientShellConfig::from_config(
        &default_cfg.config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    assert_eq!(
        default_shell.effective_space_identity_marks(),
        SpaceIdentityMarkStyle::None
    );

    for (raw, expected) in [
        ("none", SpaceIdentityMarkStyle::None),
        ("color", SpaceIdentityMarkStyle::Color),
        ("letter", SpaceIdentityMarkStyle::Letter),
    ] {
        let non_compact = load_text(&format!("[ui]\nspace_identity_marks = \"{raw}\"\n"));
        assert!(
            non_compact.diagnostics.is_empty(),
            "{:?}",
            non_compact.diagnostics
        );
        assert_eq!(non_compact.config.ui.space_identity_marks, expected);
        let shell_off = crate::chrome::ClientShellConfig::from_config(
            &non_compact.config,
            None,
            None,
            std::path::PathBuf::new(),
        );
        assert_eq!(
            shell_off.effective_space_identity_marks(),
            SpaceIdentityMarkStyle::None
        );

        let compact = load_text(&format!(
            "[ui]\ncompact_sidebar = true\nspace_identity_marks = \"{raw}\"\n"
        ));
        assert!(compact.diagnostics.is_empty(), "{:?}", compact.diagnostics);
        assert_eq!(compact.config.ui.space_identity_marks, expected);
        let shell_on = crate::chrome::ClientShellConfig::from_config(
            &compact.config,
            None,
            None,
            std::path::PathBuf::new(),
        );
        assert_eq!(shell_on.effective_space_identity_marks(), expected);
    }

    assert!(toml::from_str::<Config>("[ui]\nspace_identity_marks = \"rainbow\"\n").is_err());

    let bogus_boot = load_text("[ui]\nspace_identity_marks = \"rainbow\"\n");
    assert_eq!(
        bogus_boot.config.ui.space_identity_marks,
        SpaceIdentityMarkStyle::None
    );
    assert!(!bogus_boot.diagnostics.is_empty());

    let root = TestDir::new("hctui-config-live-marks");
    let path = root.join("config.toml");
    std::fs::write(&path, "[ui]\nspace_identity_marks = \"rainbow\"\n").unwrap();
    let bogus_live = load_live(&path).unwrap();
    assert_eq!(bogus_live.invalid_sections, vec!["ui"]);
    assert_eq!(
        bogus_live.config.ui.space_identity_marks,
        SpaceIdentityMarkStyle::None
    );
    assert!(!bogus_live.diagnostics.is_empty());
}
