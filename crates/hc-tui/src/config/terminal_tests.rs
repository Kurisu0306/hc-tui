//! `terminal.kitty_graphics`: auto-enabled by default (gated by the host
//! capability probe), with explicit override and herdr's legacy alias.

use super::tests::load_text;

fn enabled(text: &str) -> bool {
    let loaded = load_text(text);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    loaded.config.kitty_graphics_enabled()
}

fn explicit(text: &str) -> bool {
    let loaded = load_text(text);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    loaded.config.kitty_graphics_explicit()
}

#[test]
fn kitty_graphics_defaults_auto_and_honors_explicit_overrides() {
    assert!(enabled(""));
    assert!(!explicit(""));
    assert!(enabled("[ui]\nsidebar_width = 30\n"));
    assert!(!explicit("[ui]\nsidebar_width = 30\n"));
    assert!(enabled("[terminal]\nkitty_graphics = true\n"));
    assert!(explicit("[terminal]\nkitty_graphics = true\n"));
    assert!(!enabled("[terminal]\nkitty_graphics = false\n"));
    assert!(!explicit("[terminal]\nkitty_graphics = false\n"));
}

#[test]
fn legacy_experimental_key_still_overrides_default() {
    assert!(enabled("[experimental]\nkitty_graphics = true\n"));
    assert!(explicit("[experimental]\nkitty_graphics = true\n"));
    assert!(!enabled("[experimental]\nkitty_graphics = false\n"));
    assert!(!explicit("[experimental]\nkitty_graphics = false\n"));
}

#[test]
fn the_terminal_key_wins_over_the_legacy_one() {
    assert!(!enabled(
        "[terminal]\nkitty_graphics = false\n[experimental]\nkitty_graphics = true\n"
    ));
    assert!(enabled(
        "[terminal]\nkitty_graphics = true\n[experimental]\nkitty_graphics = false\n"
    ));
}

#[test]
fn herdr_only_terminal_keys_are_accepted_and_a_typo_is_flagged() {
    let text = "[terminal]\ndefault_shell = 'sh'\nshell_mode = 'login'\nnew_cwd = 'home'\n";
    assert!(load_text(text).diagnostics.is_empty());

    let loaded = load_text("[terminal]\nkitty_graphic = true\n");
    assert_eq!(
        loaded.diagnostics,
        ["unknown config key terminal.kitty_graphic; ignoring key"]
    );
}
