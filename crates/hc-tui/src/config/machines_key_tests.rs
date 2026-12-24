//! hc-tui only: the `keys.machines` binding, `prefix+m` by default.
use super::tests::load_text;

/// What `prefix` then `key` runs under the config `text`, which must load
/// without a diagnostic.
fn prefix_binding(text: &str, key: char) -> Option<crate::input::KeybindMatch> {
    let loaded = load_text(text);
    let (live, diagnostics) = loaded.config.live_keybinds_with_diagnostics().unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let key = crate::config::TerminalKey::new(
        crossterm::event::KeyCode::Char(key),
        crossterm::event::KeyModifiers::empty(),
    );
    crate::input::resolve_prefix_binding(&live.keybinds, &key)
}

#[test]
fn prefix_m_opens_the_machines_popup_without_clashing_with_a_default() {
    use crate::input::{KeybindAction, KeybindMatch};
    // No diagnostic: no other default claims the chord.
    assert!(matches!(
        prefix_binding("", 'm'),
        Some(KeybindMatch::Action(KeybindAction::Machines))
    ));
}

#[test]
fn the_machines_key_can_be_rebound() {
    use crate::input::{KeybindAction, KeybindMatch};
    let text = "[keys]\nmachines = \"prefix+f\"\n";
    assert!(matches!(
        prefix_binding(text, 'f'),
        Some(KeybindMatch::Action(KeybindAction::Machines))
    ));
    assert!(prefix_binding(text, 'm').is_none());
}

#[test]
fn a_user_binding_on_prefix_m_wins_over_the_machines_default() {
    use crate::input::{KeybindAction, KeybindMatch};
    assert!(matches!(
        prefix_binding("[keys]\nzoom = \"prefix+m\"\n", 'm'),
        Some(KeybindMatch::Action(KeybindAction::Zoom))
    ));
    let command = "[[keys.command]]\nkey = \"prefix+m\"\ncommand = \"true\"\n";
    assert!(matches!(
        prefix_binding(command, 'm'),
        Some(KeybindMatch::Command(_))
    ));
}
