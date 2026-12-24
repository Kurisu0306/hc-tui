// Derived from herdr src/config/model.rs (Apache-2.0).
use super::*;

/// Sidebar row composition (`ui.sidebar.agents` / `ui.sidebar.spaces`).
/// Re-exported from the `sidebar` module.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct CommandKeybindConfig {
    /// Key that runs a command. `prefix+g` for prefix mode or a modified chord for direct mode.
    pub key: BindingConfig,
    /// Command executed either in the background shell or inside a pane.
    pub command: String,
    /// Command execution mode. Default: "shell".
    #[serde(rename = "type")]
    pub action_type: CommandKeybindType,
    /// Optional user-defined description for this custom command.
    pub description: Option<String>,
    /// Popup geometry when type = "popup" (cells or percentage strings).
    pub width: Option<toml::Value>,
    pub height: Option<toml::Value>,
    /// Per-tab persistent float when type = "popup". Unset resolves to
    /// `popup_command_is_shell` at registration.
    pub persistent: Option<bool>,
    /// hc-tui only, shell and non-persistent popup: `"focused"` (default)
    /// runs on the focused pane's machine, `"local"` on the machine running
    /// the connected core. Under `--remote`, that is the SSH/core host, not
    /// the computer running the hc-tui client.
    pub machine: Option<String>,
}

impl CommandKeybindConfig {}

impl Default for CommandKeybindConfig {
    fn default() -> Self {
        Self {
            key: BindingConfig::empty(),
            command: String::new(),
            action_type: CommandKeybindType::Shell,
            description: None,
            width: None,
            height: None,
            persistent: None,
            machine: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CommandKeybindType {
    #[default]
    Shell,
    Pane,
    Popup,
    PluginAction,
}
