//! hc-tui only: `[ui] agent_row_status_message = true` is a shortcut for the
//! `status_message` token on the default agent rows.

use super::{AgentSidebarToken, AgentsSidebarConfig};

impl AgentsSidebarConfig {
    /// These rows with the `[ui] agent_row_status_message` shortcut applied.
    ///
    /// On, and while `rows` are still the defaults, their last line gets a
    /// `status_message` token: what a running agent says it is doing goes
    /// where a stopped one says why. Custom `rows` are the user's: they are
    /// never touched, and they show the message with the token. `rows_by_agent`
    /// is never touched either. Off, the rows come back as they are.
    pub fn with_status_message_shortcut(&self, on: bool) -> Self {
        let mut config = self.clone();
        if on && config.rows == Self::default().rows {
            let tokens = config.rows.last_mut().expect("the default rows have lines");
            tokens.push(AgentSidebarToken::StatusMessage);
        }
        config
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> AgentsSidebarConfig {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn the_shortcut_extends_only_the_default_rows() {
        let default = AgentsSidebarConfig::default();
        assert_eq!(default.with_status_message_shortcut(false), default);
        let on = default.with_status_message_shortcut(true);
        assert_eq!(on.rows[..2], default.rows[..2]);
        assert_eq!(
            on.rows[2],
            [
                AgentSidebarToken::StateReason,
                AgentSidebarToken::StatusMessage
            ]
        );
        assert_eq!(on.rows_by_agent, default.rows_by_agent);
    }

    #[test]
    fn custom_rows_and_rows_by_agent_are_never_touched() {
        let custom = parsed("rows = [['state_icon', 'agent']]\n");
        assert_eq!(custom.with_status_message_shortcut(true), custom);
        let per_agent = parsed("[rows_by_agent]\nclaude = [['agent']]\n");
        let on = per_agent.with_status_message_shortcut(true);
        assert_eq!(on.rows_by_agent, per_agent.rows_by_agent);
        assert_ne!(on.rows, per_agent.rows, "the default rows still extend");
    }
}
