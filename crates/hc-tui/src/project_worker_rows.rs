//! Agent rows: one member's row, and the rows of the hidden workers that
//! nest under it. A hidden worker has no tab and no pane, so its row carries
//! its parent's workspace and tab ids and is the only place it shows.
use super::*;
use crate::structure::Space;

/// A hidden worker's record word as a status, as the Herdr app reads a child
/// with no pane: a finished child (`done`, `ready`, `finished`) is `Idle`,
/// not an unseen completion of the parent's tab. Every other word — including
/// `error` — reads as it does for any terminal.
fn hidden_status_from_word(word: &str) -> AgentStatus {
    match word {
        "done" | "ready" | "finished" => AgentStatus::Idle,
        word => agent_status_from_word(word),
    }
}

/// Why the program stopped, from the record that says it did: its message,
/// else what it is blocked on. `None` for a program that has not stopped.
fn stop_reason(status: &Status) -> Option<String> {
    if !matches!(status.state.as_str(), "blocked" | "error") {
        return None;
    }
    let text = |value: &str| Some(clean(value).trim().to_owned()).filter(|text| !text.is_empty());
    text(&status.msg).or_else(|| {
        let kind = text(status.kind.as_deref()?)?;
        Some(match kind.as_str() {
            "permission" => "needs permission".to_owned(),
            "question" => "has a question".to_owned(),
            "auth" => "needs sign-in".to_owned(),
            _ => kind,
        })
    })
}

/// The agent row for `term` in `workspace_id`/`tab_id`. `record` is the
/// agent record selected for `term`, if any; `worker_popup` marks a hidden
/// worker's row.
pub(super) fn agent_row(
    term: &Terminal,
    workspace_id: &str,
    tab_id: &str,
    record: Option<AgentRecord<'_>>,
    focused: bool,
    worker_popup: bool,
) -> ClientShellAgent {
    let status = record.map_or(AgentStatus::Unknown, |record| record.state);
    let selected_is_root = record.is_some_and(|selected| selected.id.is_none());
    let record = record.and_then(|selected| selected.status(term));
    if let Some(note) = crate::hibernate::Hibernation::of(term) {
        return hibernated_row(term, workspace_id, tab_id, note, focused);
    }
    let status_ms_matches =
        selected_is_root || (term.status.is_none() && record.is_some_and(|s| s.state == "blocked"));
    ClientShellAgent {
        pane_id: term.address.clone(),
        workspace_id: workspace_id.to_owned(),
        tab_id: tab_id.to_owned(),
        name: term.name.as_deref().map(clean),
        parent: term.parent.clone().filter(|_| worker_popup),
        display_agent: record.map(|s| clean(&s.app)).filter(|a| !a.is_empty()),
        agent: record.map(|s| clean(&s.app)).filter(|a| !a.is_empty()),
        // `title` is the reported status title;
        // `terminal_title` is the program's OSC title —
        // distinct slots, never swapped.
        title: record.map(|s| clean(&s.title)).filter(|t| !t.is_empty()),
        terminal_title: if term.title.is_empty() {
            None
        } else {
            Some(clean(&term.title))
        },
        terminal_title_stripped: crate::chrome::title_text::stripped_terminal_title(
            &crate::sidebar::clean(&term.title),
        ),
        // The shown record's message, else the root's; a message that
        // cleans to nothing counts as none, so the root's still shows.
        status_msg: record
            .and_then(|s| crate::sidebar::clean_status_message(&s.msg))
            .or_else(|| {
                term.status
                    .as_ref()
                    .and_then(|root| crate::sidebar::clean_status_message(&root.msg))
            }),
        agent_status: status,
        reason: record.and_then(stop_reason),
        status_ms: term.status_ms.filter(|_| status_ms_matches),
        // Presentation supplies a rank from origin clocks;
        // timestamps and turns are not chronology facts.
        state_change_seq: 0,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused,
        worker_popup,
    }
}

/// The row of a hibernated pane: the agent and session title it had when
/// it was stopped — the terminal's own title is its shell's now — and the
/// time it was hibernated as its state age.
fn hibernated_row(
    term: &Terminal,
    workspace_id: &str,
    tab_id: &str,
    note: crate::hibernate::Hibernation,
    focused: bool,
) -> ClientShellAgent {
    let agent = Some(clean(&note.agent)).filter(|agent| !agent.is_empty());
    let title = note
        .title
        .as_deref()
        .map(clean)
        .filter(|title| !title.is_empty());
    ClientShellAgent {
        pane_id: term.address.clone(),
        workspace_id: workspace_id.to_owned(),
        tab_id: tab_id.to_owned(),
        name: term.name.as_deref().map(clean),
        parent: None,
        display_agent: agent.clone(),
        agent,
        title: None,
        terminal_title_stripped: title
            .as_deref()
            .and_then(crate::chrome::title_text::stripped_terminal_title),
        terminal_title: title,
        status_msg: None,
        agent_status: AgentStatus::Hibernated,
        reason: None,
        status_ms: Some(note.since_ms).filter(|since| *since > 0),
        state_change_seq: 0,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused,
        worker_popup: false,
    }
}

/// Push the rows of the hidden workers of `parent` — in creation order,
/// each followed by its own workers — onto `agents` and `agent_order`.
/// Every worker gets a row, a live reporter or not: with no tab, the row is
/// how it is reached. A worker with no status record is `Unknown`.
pub(super) fn worker_agents(
    space: &Space,
    parent: &str,
    (workspace_id, tab_id): (&str, &str),
    term_by_id: &BTreeMap<&str, &Terminal>,
    agents: &mut Vec<ClientShellAgent>,
    agent_order: &mut Vec<String>,
) {
    for hidden in space.workers.iter().filter(|w| w.parent == parent) {
        let Some(term) = term_by_id.get(hidden.address.as_str()).copied() else {
            continue;
        };
        agents.push(agent_row(
            term,
            workspace_id,
            tab_id,
            agent_record(term, hidden_status_from_word),
            false,
            true,
        ));
        agent_order.push(term.address.clone());
        worker_agents(
            space,
            &hidden.address,
            (workspace_id, tab_id),
            term_by_id,
            agents,
            agent_order,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::fixture::{agent, status};

    #[test]
    fn agent_row_forwards_root_status_ms_only_and_keeps_state_change_seq_zero() {
        let mut root_term = agent("t1", "working");
        root_term.status_ms = Some(u64::MAX);
        let root_row = agent_row(
            &root_term,
            "w1",
            "tab-1",
            agent_record(&root_term, agent_status_from_word),
            false,
            false,
        );
        assert_eq!(root_row.status_ms, Some(u64::MAX));
        assert_eq!(root_row.state_change_seq, 0);

        let mut named_winner = agent("t2", "idle");
        named_winner.status_ms = Some(1_700_000_000_000);
        named_winner.records.insert("sub".into(), status("working"));
        let named_row = agent_row(
            &named_winner,
            "w1",
            "tab-1",
            agent_record(&named_winner, agent_status_from_word),
            false,
            false,
        );
        assert_eq!(named_row.agent_status, AgentStatus::Working);
        assert_eq!(named_row.status_ms, None);
        assert_eq!(named_row.state_change_seq, 0);

        // A rootless blocked child record (e.g. startup trust prompt) carries
        // core's active status timestamp in `status_ms`.
        let mut rootless_blocked = crate::sidebar::fixture::term("t3");
        rootless_blocked.status_ms = Some(1_700_000_000_500);
        rootless_blocked
            .records
            .insert("startup/trust".into(), status("blocked"));
        let blocked_row = agent_row(
            &rootless_blocked,
            "w1",
            "tab-1",
            agent_record(&rootless_blocked, agent_status_from_word),
            false,
            false,
        );
        assert_eq!(blocked_row.agent_status, AgentStatus::Blocked);
        assert_eq!(blocked_row.status_ms, Some(1_700_000_000_500));

        // A rootless non-blocked child record does not claim `status_ms`.
        let mut rootless_working = crate::sidebar::fixture::term("t4");
        rootless_working.status_ms = Some(1_700_000_000_600);
        rootless_working
            .records
            .insert("sub".into(), status("working"));
        let working_row = agent_row(
            &rootless_working,
            "w1",
            "tab-1",
            agent_record(&rootless_working, agent_status_from_word),
            false,
            false,
        );
        assert_eq!(working_row.agent_status, AgentStatus::Working);
        assert_eq!(working_row.status_ms, None);

        let mut view = View::default();
        view.inventory_mut()
            .replace(1, vec![root_term, named_winner]);
        let projection = project_with_options(&view, None, ReadOptions::default());
        let p1 = projection
            .snapshot
            .agents
            .iter()
            .find(|a| a.pane_id == "t1")
            .unwrap();
        let p2 = projection
            .snapshot
            .agents
            .iter()
            .find(|a| a.pane_id == "t2")
            .unwrap();
        assert_eq!(p1.status_ms, Some(u64::MAX));
        assert_eq!(p1.state_change_seq, 0);
        assert_eq!(p2.status_ms, None);
        assert_eq!(p2.state_change_seq, 0);
    }
}
