use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use ratatui::layout::Rect;

use super::{LoadedConfig, load, load_live};
use crate::chrome::ClientShellConfig;
use crate::chrome::snapshot::ClientShellLayoutConfig;
use crate::config::{Config, SidebarCollapsedModeConfig, TabBarPositionConfig};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load_text(text: &str) -> LoadedConfig {
    let temp = TempDir::new("hctui-config-rail-text");
    let path = temp.0.join("config.toml");
    std::fs::write(&path, text).unwrap();
    load(&path)
}

fn layout_cfg(mode: SidebarCollapsedModeConfig) -> ClientShellLayoutConfig {
    ClientShellLayoutConfig {
        sidebar_min_width: 18,
        sidebar_max_width: 36,
        sidebar_collapsed_mode: mode,
        mobile_width_threshold: 10,
        tab_bar_position: TabBarPositionConfig::Top,
        hide_tab_bar_when_single_tab: false,
    }
}

#[test]
fn sidebar_collapsed_mode_parses_defaults_and_rejects_unknown_on_live_reload() {
    let default_loaded = load_text("");
    assert!(default_loaded.diagnostics.is_empty());
    assert_eq!(
        default_loaded.config.ui.sidebar_collapsed_mode,
        SidebarCollapsedModeConfig::Compact
    );

    for (raw, expected) in [
        ("compact", SidebarCollapsedModeConfig::Compact),
        ("hidden", SidebarCollapsedModeConfig::Hidden),
        ("rail", SidebarCollapsedModeConfig::Rail),
    ] {
        let parsed = load_text(&format!("[ui]\nsidebar_collapsed_mode = \"{raw}\"\n"));
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        assert_eq!(parsed.config.ui.sidebar_collapsed_mode, expected);

        let shell = ClientShellConfig::from_config(&parsed.config, None, None, PathBuf::new());
        assert_eq!(shell.sidebar_collapsed_mode, expected);
        assert_eq!(shell.layout_config().sidebar_collapsed_mode, expected);
    }

    assert!(toml::from_str::<Config>("[ui]\nsidebar_collapsed_mode = \"wide\"\n").is_err());

    let invalid_boot = load_text("[ui]\nsidebar_collapsed_mode = \"wide\"\n");
    assert_eq!(
        invalid_boot.config.ui.sidebar_collapsed_mode,
        SidebarCollapsedModeConfig::Compact
    );
    assert!(!invalid_boot.diagnostics.is_empty());

    let temp = TempDir::new("hctui-config-rail-live");
    let config_path = temp.0.join("config.toml");
    std::fs::write(&config_path, "[ui]\nsidebar_collapsed_mode = \"rail\"\n").unwrap();
    let valid_live = load_live(&config_path).unwrap();
    assert!(valid_live.invalid_sections.is_empty());
    assert!(valid_live.diagnostics.is_empty());
    assert_eq!(
        valid_live.config.ui.sidebar_collapsed_mode,
        SidebarCollapsedModeConfig::Rail
    );

    std::fs::write(&config_path, "[ui]\nsidebar_collapsed_mode = \"wide\"\n").unwrap();
    let invalid_live = load_live(&config_path).unwrap();
    assert_eq!(invalid_live.invalid_sections, vec!["ui"]);
    assert_eq!(
        invalid_live.config.ui.sidebar_collapsed_mode,
        SidebarCollapsedModeConfig::Compact
    );
    assert!(!invalid_live.diagnostics.is_empty());
}

#[test]
fn rail_layout_geometry_uses_five_columns_clamps_narrow_and_preserves_mobile() {
    assert_eq!(
        layout_cfg(SidebarCollapsedModeConfig::Compact)
            .layout(80, 24, true, 1, 24)
            .sidebar,
        Rect::new(0, 0, 4, 24)
    );
    assert_eq!(
        layout_cfg(SidebarCollapsedModeConfig::Hidden)
            .layout(80, 24, true, 1, 24)
            .sidebar,
        Rect::new(0, 0, 0, 24)
    );
    let rail = layout_cfg(SidebarCollapsedModeConfig::Rail).layout(80, 24, true, 2, 24);
    assert_eq!(rail.sidebar, Rect::new(0, 0, 5, 24));
    assert_eq!(rail.pane_surface.x, 5);
    assert_eq!(rail.pane_surface.width, 75);

    // Narrow clamp never consumes the final pane column.
    let mut narrow_cfg = layout_cfg(SidebarCollapsedModeConfig::Rail);
    narrow_cfg.mobile_width_threshold = 0;
    assert_eq!(narrow_cfg.layout(4, 12, true, 1, 24).sidebar.width, 3);
    assert_eq!(narrow_cfg.layout(1, 12, true, 1, 24).sidebar.width, 0);
    assert_eq!(narrow_cfg.layout(6, 12, true, 1, 24).sidebar.width, 5);

    // Mobile breakpoint ignores collapsed mode completely.
    let mobile = layout_cfg(SidebarCollapsedModeConfig::Rail).layout(10, 24, true, 1, 24);
    assert_eq!(mobile.sidebar, Rect::default());
    assert_eq!(mobile.mobile_header, Rect::new(0, 0, 10, 2));

    // Expanded width ignores sidebar_collapsed_mode.
    assert_eq!(
        layout_cfg(SidebarCollapsedModeConfig::Rail)
            .layout(80, 24, false, 1, 24)
            .sidebar,
        Rect::new(0, 0, 24, 24)
    );
}
