// Derived from the herdr fork's src/ui/sidebar/tokens.rs tests (Apache-2.0).
//! The agent rows the default config resolves to, and the `agent_icon` token.
use super::*;
use crate::chrome::detect::Agent;

fn context<'a>(
    agent: Option<Agent>,
    title: Option<&'a str>,
    tokens: &'a std::collections::HashMap<String, String>,
) -> AgentTokenContext<'a> {
    AgentTokenContext {
        reason: None,
        status_message: None,
        machine: None,
        workspace: "herdr",
        tab: Some("1"),
        pane: None,
        agent_label: Some("claude"),
        terminal_title: title,
        terminal_title_stripped: title,
        canonical_agent: agent,
        tokens,
    }
}

fn kinds(rows: Vec<Vec<ResolvedToken>>) -> Vec<Vec<ResolvedTokenKind>> {
    rows.into_iter()
        .map(|row| row.into_iter().map(|token| token.kind).collect())
        .collect()
}

#[test]
fn the_default_rows_lead_with_the_title_and_spell_out_only_a_state_that_needs_a_look() {
    let config = AgentsSidebarConfig::default();
    let tokens = Default::default();
    let title = || ResolvedTokenKind::TerminalTitle("fix the login bug".into());
    let agent = || ResolvedTokenKind::Agent("claude".into());
    for quiet in ["idle", "working", "unknown"] {
        let rows = agent_rows(
            &config,
            context(None, Some("fix the login bug"), &tokens),
            quiet,
        );
        assert_eq!(
            kinds(rows),
            [vec![ResolvedTokenKind::StateIcon, title()], vec![agent()]],
            "{quiet}"
        );
    }
    for loud in ["done", "blocked"] {
        let rows = agent_rows(
            &config,
            context(None, Some("fix the login bug"), &tokens),
            loud,
        );
        assert_eq!(
            kinds(rows)[1],
            [agent(), ResolvedTokenKind::StateText(loud.into())],
            "{loud}"
        );
    }
}

#[test]
fn an_agent_without_a_title_keeps_its_state_icon_on_the_first_row() {
    let config = AgentsSidebarConfig::default();
    let tokens = Default::default();
    let rows = agent_rows(&config, context(None, None, &tokens), "idle");
    assert_eq!(
        kinds(rows),
        [
            vec![ResolvedTokenKind::StateIcon],
            vec![ResolvedTokenKind::Agent("claude".into())]
        ]
    );
}

#[test]
fn the_agent_icon_is_one_cell_per_known_agent_and_a_neutral_mark_otherwise() {
    let config = AgentsSidebarConfig {
        rows: vec![vec![AgentSidebarToken::AgentIcon, AgentSidebarToken::Agent]],
        ..Default::default()
    };
    let tokens = Default::default();
    for (agent, icon) in [
        (Some(Agent::Claude), "✳"),
        (Some(Agent::Codex), "❂"),
        (Some(Agent::Gemini), "✦"),
        (Some(Agent::Pi), "π"),
        (None, "◆"),
    ] {
        let rows = agent_rows(&config, context(agent, None, &tokens), "idle");
        assert_eq!(rows[0][0].kind, ResolvedTokenKind::AgentIcon(icon));
        assert_eq!(unicode_width::UnicodeWidthStr::width(icon), 1, "{icon}");
        // Like the state icon, it is followed by a space, not a dot.
        assert_eq!(separator(&rows[0][0], &rows[0][1]), " ");
    }
}

#[test]
fn the_agent_icon_is_a_configurable_token() {
    let config: crate::config::Config =
        toml::from_str("[ui.sidebar.agents]\nrows = [[\"agent_icon\", \"agent\"]]\n").unwrap();
    assert_eq!(
        config.ui.sidebar.agents.rows,
        [vec![AgentSidebarToken::AgentIcon, AgentSidebarToken::Agent]]
    );
}
