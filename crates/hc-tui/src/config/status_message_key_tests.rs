//! hc-tui only: the `[ui] agent_row_status_message` key, off by default.
use super::tests::load_text;

#[test]
fn agent_row_status_message_defaults_off_and_parses_cleanly() {
    let def = load_text("");
    assert!(def.diagnostics.is_empty(), "{:?}", def.diagnostics);
    assert!(!def.config.ui.agent_row_status_message);

    let off = load_text("[ui]\nagent_row_status_message = false\n");
    assert!(off.diagnostics.is_empty(), "{:?}", off.diagnostics);
    assert!(!off.config.ui.agent_row_status_message);
    let shell_off = crate::chrome::ClientShellConfig::from_config(
        &off.config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    assert!(!shell_off.agent_row_status_message);

    let on = load_text("[ui]\nagent_row_status_message = true\n");
    assert!(on.diagnostics.is_empty(), "{:?}", on.diagnostics);
    assert!(on.config.ui.agent_row_status_message);
    let shell = crate::chrome::ClientShellConfig::from_config(
        &on.config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    assert!(shell.agent_row_status_message);
}
