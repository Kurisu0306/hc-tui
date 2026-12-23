//! Agent rows: one member's row, and the rows of the hidden workers that
//! nest under it. A hidden worker has no tab and no pane, so its row carries
//! its parent's workspace and tab ids and is the only place it shows.
use super::*;
use crate::structure::Space;

/// A hidden worker's record word as a status, as the Herdr app reads a child
/// with no pane: a finished child (`done`, `ready`, `finished`) is `Idle`,
/// not an unseen completion of the parent's tab.
/// Every other word reads as it does for any terminal.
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
    let record = record.and_then(|selected| selected.status(term));
    if let Some(note) = crate::hibernate::Hibernation::of(term) {
        return hibernated_row(term, workspace_id, tab_id, note, focused);
    }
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
        agent_status: status,
        reason: record.and_then(stop_reason),
        // Presentation supplies a rank from origin clocks;
        // timestamps and turns are not chronology facts.
        state_change_seq: 0,
        // Only a reported status has a change worth dating.
        state_changed_at_ms: record.and(term.status_ms),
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
        agent_status: AgentStatus::Hibernated,
        reason: None,
        state_change_seq: 0,
        state_changed_at_ms: Some(note.since_ms).filter(|since| *since > 0),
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
