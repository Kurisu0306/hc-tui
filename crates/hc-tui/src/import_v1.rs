// The snapshot types and the public id encoding are derived from the
// Kurisu0306/herdr fork's src/persist/snapshot.rs and src/workspace.rs
// (Apache-2.0).
//! Importing a Herdr v1 session into hc.
//!
//! Herdr v1 saves its workspaces, tabs, split trees and each pane's
//! directory and agent session in `session.json`. This module reads that
//! file into a [`Plan`]: the same spaces, tabs and splits, one shell per
//! pane in the pane's directory, and every pane that held a resumable
//! agent session hibernated (`crate::hibernate`) — nothing is started
//! until its pane is woken, so an import never launches a dozen agents at
//! once or resumes a session its v1 pane still holds.
//!
//! Two optional sources fill in what the file does not hold while the v1
//! server is still running: `herdr pane list` (each pane's title, and
//! which panes run an agent) and the agents' own processes (the session of
//! an agent v1 has no session reference for). `operations::import` writes
//! the plan to the core.

use crate::hibernate::{self, Hibernation};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    #[serde(default)]
    pub active: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct Workspace {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub custom_name: Option<String>,
    pub identity_cwd: String,
    #[serde(default)]
    pub public_pane_numbers: HashMap<u32, usize>,
    #[serde(default)]
    pub tabs: Vec<Tab>,
    #[serde(default)]
    pub active_tab: usize,
}

#[derive(Debug, Deserialize)]
pub struct Tab {
    #[serde(default)]
    pub custom_name: Option<String>,
    pub layout: Layout,
    #[serde(default)]
    pub panes: HashMap<u32, Pane>,
    #[serde(default)]
    pub zoomed: bool,
    #[serde(default)]
    pub focused: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub enum Layout {
    Pane(u32),
    Split {
        direction: Direction,
        ratio: f32,
        first: Box<Layout>,
        second: Box<Layout>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Direction {
    Horizontal,
    Vertical,
}

#[derive(Debug, Default, Deserialize)]
pub struct Pane {
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub agent_session: Option<AgentSession>,
    #[serde(default)]
    pub agent_resume: Option<AgentResume>,
    #[serde(default)]
    pub agent_state_change: Option<AgentStateChange>,
    #[serde(default)]
    pub hibernated: Option<V1Hibernation>,
}

#[derive(Debug, Deserialize)]
pub struct AgentSession {
    pub agent: String,
    pub value: String,
}

/// A resume command the agent itself reported to v1.
#[derive(Debug, Deserialize)]
pub struct AgentResume {
    pub agent: String,
    pub argv: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct AgentStateChange {
    #[serde(default)]
    pub at_ms: u64,
}

#[derive(Debug, Default, Deserialize)]
pub struct V1Hibernation {
    #[serde(default)]
    pub terminal_title: Option<String>,
}

/// What a core already holds, so an import adds only what is missing.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Present {
    /// Every agent session already on the core, hibernated or running, by
    /// `hibernate::session_key`: the program and the session it resumes.
    pub sessions: std::collections::BTreeSet<(String, String)>,
    /// The spaces the core shows, by name, with each one's id.
    pub spaces: BTreeMap<String, String>,
}

/// What an import will create.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub spaces: Vec<SpacePlan>,
    /// The space that was active in v1.
    pub active: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpacePlan {
    /// The core already shows a space of this name: the tabs join it.
    pub into_existing: bool,
    /// The workspace's directory in v1.
    pub cwd: String,
    pub name: String,
    /// The name was chosen by hand in v1, so it wins over a repository's.
    pub custom_label: bool,
    pub tabs: Vec<TabPlan>,
    pub active_tab: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabPlan {
    pub name: Option<String>,
    pub root: PlanTree,
    /// The tab's panes in tree order; `PlanTree::Pane` indexes this.
    pub panes: Vec<PanePlan>,
    pub focused: Option<usize>,
    pub zoomed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlanTree {
    Pane(usize),
    Split {
        vertical: bool,
        ratio: f32,
        first: Box<PlanTree>,
        second: Box<PlanTree>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PanePlan {
    pub cwd: String,
    /// The pane's hand-set name.
    pub label: Option<String>,
    /// The pane's public id in v1 (`w2:pZ`), which `herdr pane list` and
    /// the pane's processes (`HERDR_PANE_ID`) name it by.
    pub public_id: Option<String>,
    pub agent: Option<AgentPlan>,
}

/// An agent a pane held in v1.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentPlan {
    pub agent: String,
    /// The command that resumes its session; `None` when no session is
    /// known, in which case the pane is imported as a plain shell.
    pub argv: Option<Vec<String>>,
    pub title: Option<String>,
    pub since_ms: u64,
}

impl AgentPlan {
    /// The note the imported pane carries, when the session can be resumed.
    pub(crate) fn hibernation(&self) -> Option<Hibernation> {
        Some(Hibernation {
            agent: self.agent.clone(),
            argv: self.argv.clone()?,
            title: self.title.clone(),
            since_ms: self.since_ms,
        })
    }
}

/// v1's public ids count in bijective base 32 over this alphabet.
const PUBLIC_ID_ALPHABET: &[u8; 32] = b"123456789ABCDEFGHJKMNPQRSTVWXYZ0";

fn public_number(mut value: usize) -> String {
    let mut encoded = Vec::new();
    while value > 0 {
        encoded.push(PUBLIC_ID_ALPHABET[(value - 1) % 32]);
        value = (value - 1) / 32;
    }
    encoded.reverse();
    String::from_utf8(encoded).expect("the alphabet is ASCII")
}

fn public_pane_id(workspace: &Workspace, pane: u32) -> Option<String> {
    let id = workspace.id.as_deref()?;
    let number = *workspace.public_pane_numbers.get(&pane)?;
    Some(format!("{id}:p{}", public_number(number)))
}

fn basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    trimmed
        .rsplit('/')
        .next()
        .filter(|b| !b.is_empty())
        .unwrap_or(trimmed)
}

fn text(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

fn agent_of(pane: &Pane) -> Option<AgentPlan> {
    let since_ms = pane.agent_state_change.as_ref().map_or(0, |c| c.at_ms);
    let title = pane
        .hibernated
        .as_ref()
        .and_then(|h| text(&h.terminal_title));
    if let Some(resume) = &pane.agent_resume
        && resume
            .argv
            .first()
            .is_some_and(|program| !program.is_empty())
    {
        return Some(AgentPlan {
            agent: resume.agent.clone(),
            argv: Some(resume.argv.clone()),
            title,
            since_ms,
        });
    }
    let session = pane.agent_session.as_ref()?;
    let agent = hibernate::resumable_agent(&session.agent).unwrap_or(session.agent.as_str());
    Some(AgentPlan {
        agent: agent.to_owned(),
        argv: hibernate::resume_argv(agent, &session.value),
        title,
        since_ms,
    })
}

impl PlanTree {
    /// The tree without the panes `renumber` drops, the rest renumbered. A
    /// split that loses a side becomes its other side.
    fn retain(&self, renumber: &[Option<usize>]) -> Option<PlanTree> {
        match self {
            PlanTree::Pane(index) => renumber.get(*index).copied().flatten().map(PlanTree::Pane),
            PlanTree::Split {
                vertical,
                ratio,
                first,
                second,
            } => match (first.retain(renumber), second.retain(renumber)) {
                (Some(first), Some(second)) => Some(PlanTree::Split {
                    vertical: *vertical,
                    ratio: *ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            },
        }
    }
}

fn tree_of(layout: &Layout, index: &BTreeMap<u32, usize>) -> Option<PlanTree> {
    Some(match layout {
        Layout::Pane(id) => PlanTree::Pane(*index.get(id)?),
        Layout::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            // A side that names no pane collapses into the other.
            match (tree_of(first, index), tree_of(second, index)) {
                (Some(first), Some(second)) => PlanTree::Split {
                    vertical: *direction == Direction::Vertical,
                    ratio: if ratio.is_finite() && *ratio > 0.0 && *ratio < 1.0 {
                        *ratio
                    } else {
                        0.5
                    },
                    first: Box::new(first),
                    second: Box::new(second),
                },
                (Some(only), None) | (None, Some(only)) => only,
                (None, None) => return None,
            }
        }
    })
}

fn leaves(layout: &Layout, out: &mut Vec<u32>) {
    match layout {
        Layout::Pane(id) => {
            if !out.contains(id) {
                out.push(*id);
            }
        }
        Layout::Split { first, second, .. } => {
            leaves(first, out);
            leaves(second, out);
        }
    }
}

/// The plan for `session`. Workspaces and tabs with no pane are left out.
pub fn plan(session: &Session) -> Plan {
    let mut spaces = Vec::new();
    let mut active = None;
    for (workspace_index, workspace) in session.workspaces.iter().enumerate() {
        let mut tabs = Vec::new();
        let mut active_tab = 0;
        for (tab_index, tab) in workspace.tabs.iter().enumerate() {
            let mut ids = Vec::new();
            leaves(&tab.layout, &mut ids);
            let index: BTreeMap<u32, usize> =
                ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
            let Some(root) = tree_of(&tab.layout, &index) else {
                continue;
            };
            let panes = ids
                .iter()
                .map(|id| {
                    let pane = tab.panes.get(id);
                    PanePlan {
                        cwd: pane
                            .map(|pane| pane.cwd.as_str())
                            .filter(|cwd| !cwd.is_empty())
                            .unwrap_or(&workspace.identity_cwd)
                            .to_owned(),
                        label: pane.and_then(|pane| text(&pane.label)),
                        public_id: public_pane_id(workspace, *id),
                        agent: pane.and_then(agent_of),
                    }
                })
                .collect();
            if tab_index == workspace.active_tab {
                active_tab = tabs.len();
            }
            tabs.push(TabPlan {
                name: text(&tab.custom_name),
                root,
                panes,
                focused: tab.focused.and_then(|id| index.get(&id).copied()),
                zoomed: tab.zoomed,
            });
        }
        if tabs.is_empty() {
            continue;
        }
        if session.active == Some(workspace_index) {
            active = Some(spaces.len());
        }
        let custom = text(&workspace.custom_name);
        spaces.push(SpacePlan {
            into_existing: false,
            cwd: workspace.identity_cwd.clone(),
            custom_label: custom.is_some(),
            name: custom.unwrap_or_else(|| basename(&workspace.identity_cwd).to_owned()),
            tabs,
            active_tab,
        });
    }
    Plan { spaces, active }
}

impl Plan {
    fn panes_mut(&mut self) -> impl Iterator<Item = &mut PanePlan> {
        self.spaces
            .iter_mut()
            .flat_map(|space| space.tabs.iter_mut())
            .flat_map(|tab| tab.panes.iter_mut())
    }

    /// Leave out what `present` says the core already has, so an import can
    /// be run again without doubling anything. Returns how many agent
    /// sessions were left out.
    ///
    /// - A pane whose agent session is already on the core is dropped.
    /// - In a space the core already shows, a tab left with no agent is
    ///   dropped too: its shells came over with an earlier import. What
    ///   remains joins that space.
    /// - A space the core does not show comes over whole.
    pub fn retain_missing(&mut self, present: &Present) -> usize {
        let mut skipped = 0;
        let active = self
            .active
            .and_then(|index| self.spaces.get(index))
            .map(|s| s.name.clone());
        for space in &mut self.spaces {
            space.into_existing = present.spaces.contains_key(&space.name);
            for tab in &mut space.tabs {
                let mut next = 0;
                let renumber: Vec<Option<usize>> = tab
                    .panes
                    .iter()
                    .map(|pane| {
                        let here = pane
                            .agent
                            .as_ref()
                            .and_then(|agent| agent.argv.as_ref())
                            .and_then(|argv| hibernate::session_key(argv))
                            .is_some_and(|key| present.sessions.contains(&key));
                        if here {
                            skipped += 1;
                            return None;
                        }
                        next += 1;
                        Some(next - 1)
                    })
                    .collect();
                if renumber.iter().all(Option::is_some) {
                    continue;
                }
                let mut index = 0;
                tab.panes.retain(|_| {
                    index += 1;
                    renumber[index - 1].is_some()
                });
                tab.focused = tab
                    .focused
                    .and_then(|focused| renumber.get(focused).copied().flatten());
                if tab.panes.len() < 2 {
                    tab.zoomed = false;
                }
                if let Some(root) = tab.root.retain(&renumber) {
                    tab.root = root;
                }
            }
            let existing = space.into_existing;
            // The open tab stays the open one when it is kept; a tab that
            // was left out hands over to the first.
            let mut kept = Vec::new();
            space.tabs.retain(|tab| {
                let keep = !tab.panes.is_empty()
                    && (!existing || tab.panes.iter().any(|pane| pane.agent.is_some()));
                kept.push(keep);
                keep
            });
            space.active_tab = match kept.get(space.active_tab) {
                Some(true) => kept[..space.active_tab]
                    .iter()
                    .filter(|keep| **keep)
                    .count(),
                _ => 0,
            };
        }
        self.spaces.retain(|space| !space.tabs.is_empty());
        self.active =
            active.and_then(|name| self.spaces.iter().position(|space| space.name == name));
        skipped
    }

    /// Name each space that has no hand-set name the way v1 shows it:
    /// `repository(directory)` gives the name of the repository the
    /// directory is in, and a plain directory keeps its own name.
    pub fn name_spaces(&mut self, repository: impl Fn(&str) -> Option<String>) {
        for space in &mut self.spaces {
            if !space.custom_label
                && let Some(name) = repository(&space.cwd).filter(|name| !name.is_empty())
            {
                space.name = name;
            }
        }
    }

    /// Fill in titles and running agents from `herdr pane list`'s JSON —
    /// what the v1 server knows now and its snapshot does not hold.
    pub fn apply_pane_list(&mut self, listing: &serde_json::Value) {
        let panes = listing
            .pointer("/result/panes")
            .or_else(|| listing.get("panes"))
            .unwrap_or(listing);
        let Some(panes) = panes.as_array() else {
            return;
        };
        let live: HashMap<&str, &serde_json::Value> = panes
            .iter()
            .filter_map(|pane| Some((pane.get("pane_id")?.as_str()?, pane)))
            .collect();
        for pane in self.panes_mut() {
            let Some(row) = pane.public_id.as_deref().and_then(|id| live.get(id)) else {
                continue;
            };
            let field = |name: &str| {
                row.get(name)
                    .and_then(|value| value.as_str())
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
            };
            let running = field("agent").and_then(hibernate::resumable_agent);
            if pane.agent.is_none()
                && let Some(agent) = running
            {
                pane.agent = Some(AgentPlan {
                    agent: agent.to_owned(),
                    argv: None,
                    title: None,
                    since_ms: 0,
                });
            }
            if let Some(agent) = pane.agent.as_mut()
                && agent.title.is_none()
            {
                agent.title = field("terminal_title_stripped")
                    .or_else(|| field("terminal_title"))
                    .map(str::to_owned);
            }
        }
    }

    /// Ask `find` for the session of every agent pane that has none:
    /// `find(public pane id, agent)` returns the command that resumes it.
    pub fn discover_sessions(&mut self, find: impl Fn(&str, &str) -> Option<Vec<String>>) {
        for pane in self.panes_mut() {
            let (Some(public_id), Some(agent)) = (pane.public_id.as_deref(), pane.agent.as_mut())
            else {
                continue;
            };
            if agent.argv.is_none()
                && let Some(argv) = find(public_id, &agent.agent)
            {
                agent.argv = Some(argv);
            }
        }
    }

    /// (spaces, tabs, panes, agents that can be woken, agents that cannot).
    pub fn counts(&self) -> (usize, usize, usize, usize, usize) {
        let tabs = self.spaces.iter().map(|space| space.tabs.len()).sum();
        let panes = self
            .spaces
            .iter()
            .flat_map(|space| &space.tabs)
            .flat_map(|tab| &tab.panes);
        let (mut total, mut resumable, mut lost) = (0, 0, 0);
        for pane in panes {
            total += 1;
            match &pane.agent {
                Some(agent) if agent.argv.is_some() => resumable += 1,
                Some(_) => lost += 1,
                None => {}
            }
        }
        (self.spaces.len(), tabs, total, resumable, lost)
    }

    /// What the import will do, one line per pane.
    pub fn describe(&self) -> String {
        let mut out = String::new();
        for space in &self.spaces {
            out.push_str(&format!(
                "{}{}\n",
                space.name,
                if space.into_existing {
                    " (added to the space already here)"
                } else {
                    ""
                }
            ));
            for (index, tab) in space.tabs.iter().enumerate() {
                let name = tab.name.clone().unwrap_or_else(|| (index + 1).to_string());
                out.push_str(&format!("  tab {name}\n"));
                for pane in &tab.panes {
                    let what = match &pane.agent {
                        Some(agent) => match &agent.argv {
                            Some(argv) => format!(
                                "{} — hibernated, wakes with `{}`{}",
                                agent.agent,
                                hibernate::shell_line(argv),
                                agent
                                    .title
                                    .as_deref()
                                    .map(|title| format!(" ({title})"))
                                    .unwrap_or_default()
                            ),
                            None => {
                                format!("{} — no session known: imported as a shell", agent.agent)
                            }
                        },
                        None => "shell".to_owned(),
                    };
                    out.push_str(&format!("    {}  {what}\n", pane.cwd));
                }
            }
        }
        let (spaces, tabs, panes, resumable, lost) = self.counts();
        out.push_str(&format!(
            "{spaces} spaces, {tabs} tabs, {panes} panes; {resumable} agents hibernated"
        ));
        if lost > 0 {
            out.push_str(&format!(", {lost} agents without a session"));
        }
        out.push('\n');
        out
    }
}

/// The command that resumes the agent in v1 pane `public_id`, read from the
/// pane's own processes: every process of a v1 pane carries
/// `HERDR_PANE_ID`. Linux only (`/proc`); elsewhere nothing is found.
pub fn session_from_processes(
    public_id: &str,
    agent: &str,
    home: &std::path::Path,
) -> Option<Vec<String>> {
    let wanted = format!("HERDR_PANE_ID={public_id}");
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|name| name.parse::<i32>().ok()) else {
            continue;
        };
        let Ok(environ) = std::fs::read(entry.path().join("environ")) else {
            continue;
        };
        if !environ
            .split(|byte| *byte == 0)
            .any(|var| var == wanted.as_bytes())
        {
            continue;
        }
        let open_files = || {
            let fds = std::fs::read_dir(entry.path().join("fd")).ok()?;
            let open: Vec<String> = fds
                .flatten()
                .filter_map(|fd| std::fs::read_link(fd.path()).ok())
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            Some(open.join("\n"))
        };
        let found = match agent {
            "claude" => {
                std::fs::read_to_string(home.join(".claude/sessions").join(format!("{pid}.json")))
                    .ok()
                    .and_then(|text| hibernate::claude_session(&text, pid))
            }
            "codex" => open_files().and_then(|open| hibernate::codex_session(&open)),
            "agy" => open_files().and_then(|open| hibernate::agy_session(&open)),
            _ => None,
        };
        let Some(session) = found else {
            continue;
        };
        // The agent's own command line, so a resume keeps its flags.
        let running: Vec<String> = std::fs::read(entry.path().join("cmdline"))
            .unwrap_or_default()
            .split(|byte| *byte == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect();
        return hibernate::resume_argv_like(agent, &session, &running);
    }
    None
}

#[cfg(test)]
#[path = "import_v1_tests.rs"]
mod tests;
