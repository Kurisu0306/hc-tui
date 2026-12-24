//! hc-tui only: the `[ui] workspace_tab_rows` key, off by default.
use super::tests::load_text;

#[test]
fn workspace_tab_rows_defaults_off_and_parses_cleanly() {
    let def = load_text("");
    assert!(def.diagnostics.is_empty(), "{:?}", def.diagnostics);
    assert!(!def.config.ui.workspace_tab_rows);

    let on = load_text("[ui]\nworkspace_tab_rows = true\n");
    assert!(on.diagnostics.is_empty(), "{:?}", on.diagnostics);
    assert!(on.config.ui.workspace_tab_rows);
    let shell = crate::chrome::ClientShellConfig::from_config(
        &on.config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    assert!(shell.workspace_tab_rows);
}
