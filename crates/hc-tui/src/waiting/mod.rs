//! Waiting: a presentation-only overlay for agents whose own turn is
//! quiet while work they started still runs — a background tool shell
//! (every agent), or what an agent with an exact layer-2 entry reports
//! itself. It stands in for a shown `Idle`, and for a shown `Working`
//! only where a layer-2 entry covers the `working` word (Claude Code
//! keeps reporting `working` while background tasks outlive its turn).
//! The rules here are pure: the wire probes (`machine.exec`,
//! `file.read`) and the live-state plumbing live in `app/waiting.rs`,
//! the visual in `chrome/status.rs`. Nothing here mutates core status,
//! seen state or notifications — a Waiting verdict only ever decides
//! whether a shown `Idle` or `Working` draws as `waiting`.

pub(crate) mod claude;
pub(crate) mod ps;

use crate::chrome::status::AgentStatus;
use hc_proto::terminal::Terminal;
use std::time::Instant;

/// How long after the agent's own start a tool shell may appear before
/// it counts: younger shells are startup helpers, not waiting
/// evidence.
pub(crate) const STARTUP_WINDOW_SECS: u64 = 20;

/// An exact layer-2 entry: a rule verified against the program's own
/// binary or docs, keyed by the effective record's `app`. Programs
/// without an entry get the process layer only, and only on an idle
/// word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layer2 {
    /// Claude Code's per-process sessions file reports `shell` while
    /// background tasks (shells, monitors, in-process sub agents)
    /// outlive the turn. Read with `file.read`, only `pid` and
    /// `status` are consumed.
    ClaudeSessions,
}

/// The agent's exact entry for its current word, when one exists.
/// Claude Code reports `working` while its background tasks still run
/// after the turn, so its sessions file covers that word too: `shell`
/// there is Waiting, `busy` keeps Working.
pub(crate) fn layer2_for(app: &str, word: &str) -> Option<Layer2> {
    match (app, word) {
        ("claude-code", "idle" | "done" | "working") => Some(Layer2::ClaudeSessions),
        _ => None,
    }
}

/// The terminal identity one probe answers for: the state word, the
/// foreground pid, the incarnation, the winning record and, on a
/// `working` word, the root's turn key. Any change drops the verdict —
/// stale evidence never overlays a new state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    /// The foreground pid the process layer walks descendants of.
    pub pid: i32,
    /// The terminal incarnation — a rerun is a different agent run.
    pub created_ms: u64,
    /// The effective record's name (`None` = the root record).
    pub record: Option<String>,
    /// The effective record's raw state word.
    pub word: String,
    /// On a `working` word only: the root record's `state` and `msg`.
    /// Claude Code keeps `working` across "background tasks only" and
    /// a new turn, but its message moves from "N shells still running"
    /// to the task title, so a new turn drops a Waiting verdict at once.
    /// Empty on an idle word: message churn there must not reset the
    /// process layer's two-listing count.
    pub turn_key: Option<(String, String)>,
}

impl Fingerprint {
    /// The probe identity of `term`, `None` when it cannot be probed:
    /// not a live reporter, no foreground pid, or a word the overlay
    /// never covers (blocked, error, unknown).
    pub(crate) fn of(term: &Terminal) -> Option<Self> {
        if !term.is_live_reporter() {
            return None;
        }
        let pid = term.foreground.as_ref()?.pid;
        let effective = crate::sidebar::effective(term)?;
        let word = match &effective.word {
            crate::sidebar::status::Word::Idle => "idle",
            crate::sidebar::status::Word::Done => "done",
            crate::sidebar::status::Word::Working { .. } => "working",
            _ => return None,
        };
        let turn_key = (word == "working").then(|| {
            term.status
                .as_ref()
                .map(|root| (root.state.clone(), root.msg.clone()))
                .unwrap_or_default()
        });
        Some(Fingerprint {
            pid,
            created_ms: term.created_ms,
            record: effective.record.clone(),
            word: word.to_owned(),
            turn_key,
        })
    }
}

impl Fingerprint {
    /// The same agent turn with only the root's message moved (on a
    /// `working` word, "2 shells still running" to "1 shell still
    /// running", or a busy turn's title): pid, incarnation, record, word
    /// and root state all match. Such a change re-probes but keeps the
    /// verdict until the probe answers; any other change drops it.
    pub(crate) fn message_moved(&self, previous: &Fingerprint) -> bool {
        let state = |fp: &Fingerprint| fp.turn_key.as_ref().map(|(state, _)| state.clone());
        self != previous
            && self.pid == previous.pid
            && self.created_ms == previous.created_ms
            && self.record == previous.record
            && self.word == previous.word
            && self.turn_key.is_some()
            && state(self) == state(previous)
    }
}

/// What one probe cycle asks of a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProbePlan {
    /// The terminal's address — results route back on it.
    pub address: String,
    /// `machine.exec`/`file.read`'s `on`: the machine the terminal
    /// runs on; `None` is the local machine.
    pub machine: Option<String>,
    /// The identity the verdict applies to.
    pub fingerprint: Fingerprint,
    /// Layer 1: walk `fingerprint.pid`'s descendants for tool shells.
    pub process_tree: bool,
    /// Layer 2: the agent's exact entry, when it has one.
    pub layer2: Option<Layer2>,
}

/// The probes one cycle runs for `term`, `None` when nothing applies.
pub(crate) fn probe_plan(term: &Terminal) -> Option<ProbePlan> {
    let fingerprint = Fingerprint::of(term)?;
    let status = crate::project::effective_status(term)?;
    let (process_tree, layer2) = match fingerprint.word.as_str() {
        "idle" | "done" => (true, layer2_for(&status.app, &fingerprint.word)),
        "working" => (false, layer2_for(&status.app, &fingerprint.word)),
        _ => return None,
    };
    (process_tree || layer2.is_some()).then(|| ProbePlan {
        address: term.address.clone(),
        machine: crate::project::machine_of(&term.address).map(str::to_owned),
        fingerprint,
        process_tree,
        layer2,
    })
}

/// A probe's verdict for one terminal.
#[derive(Debug, Clone)]
pub(crate) struct Verdict {
    /// The identity it was probed against — a stale verdict never
    /// applies to a changed state, pid, incarnation or record.
    pub fingerprint: Fingerprint,
    /// Background work was found: the same tool shell showed in two
    /// consecutive listings, or a layer-2 entry reported it.
    pub waiting: bool,
    /// The last listing sighted a tool shell once — not evidence yet,
    /// but the next listing decides, so the fast cadence applies.
    pub candidate: bool,
    /// When the cycle was queued — the re-probe cadence counts from it.
    pub probed_at: Instant,
    /// The root's message moved since the probe (`message_moved`): the
    /// verdict still shows, provisionally, and the terminal re-probes
    /// as soon as the minimum spacing allows.
    pub reprobe: bool,
}

/// Live verdicts by terminal address.
pub(crate) type Verdicts = std::collections::HashMap<String, Verdict>;

impl Verdict {
    /// Whether this verdict presents Waiting over `status`: any Waiting
    /// verdict over a shown `Idle`; over a shown `Working` only when it
    /// was probed for a `working` word — that verdict can only come from
    /// a layer-2 entry (the process layer never runs on `working`) and
    /// drops with its fingerprint the moment the turn moves on.
    fn covers(&self, status: AgentStatus) -> bool {
        self.waiting
            && match status {
                AgentStatus::Idle => true,
                AgentStatus::Working => self.fingerprint.word == "working",
                _ => false,
            }
    }
}

/// The presentation overlay: Waiting stands in for a shown `Idle`, or
/// a shown `Working` its verdict covers. An unseen `Done` keeps its
/// completion, `Blocked` always wins, every other status passes
/// through.
pub(crate) fn overlay(status: AgentStatus, verdict: Option<&Verdict>) -> AgentStatus {
    if verdict.is_some_and(|verdict| verdict.covers(status)) {
        AgentStatus::Waiting
    } else {
        status
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ps_tests.rs"]
mod ps_tests;

#[cfg(test)]
#[path = "claude_tests.rs"]
mod claude_tests;
