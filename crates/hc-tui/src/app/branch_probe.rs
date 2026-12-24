// Derived from herdr-app src/window.rs (`track_folders`) (Apache-2.0).
//! The workspace branch probe on cores without `repository_facts`: the
//! cadence tick and the sidebar overlay. The worker
//! (`branch_probe_worker`) connects lazily like the Waiting worker (no
//! eligible terminal, no connection) and runs one `machine.exec` of the
//! read-only `git rev-parse` per machine and folder, however many
//! terminals are there, each machine on its own lane. A machine whose
//! exec is denied, not offered or rejects the probe's params is not asked
//! again on that connection; any other error is asked again on the next
//! trigger.
//! Every failure leaves the branch blank, with no notice and nothing
//! logged. The rules live in `crate::workspace_branch`; docs/sidebar.md
//! describes the behaviour.

use super::branch_probe_worker::spawn_worker;
use super::*;
use crate::chrome::snapshot::ClientShellPane;
use crate::workspace_branch::{self, Answer, Check};
use hc_proto::watch::{Link, OpenRpc};
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

/// How soon a tick retries after a full request channel.
const RETRY: Duration = Duration::from_secs(1);

/// One folder on one machine; its answer serves every terminal there.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Ask {
    /// `machine.exec`'s `on`; `None` is the connected core's machine.
    pub machine: Option<String>,
    pub cwd: String,
}

/// A folder's answer, routed back to the terminals still there.
#[derive(Debug, Clone)]
pub(super) struct Reply {
    pub ask: Ask,
    pub answer: Answer,
}

/// The probe's live state on the app.
pub(super) struct BranchProbe {
    /// The last ask per terminal address: the cadence's memory.
    pub(super) checks: HashMap<String, Check>,
    /// The last answer per terminal address.
    pub(super) answers: HashMap<String, Answer>,
    tx: mpsc::Sender<Vec<Ask>>,
    /// Holds the request end until `set_operations` starts the worker.
    req_rx: Option<mpsc::Receiver<Vec<Ask>>>,
    res_tx: mpsc::Sender<Reply>,
    pub(super) rx: mpsc::Receiver<Reply>,
    /// Aborted on drop, like the Waiting worker.
    task: Option<tokio::task::JoinHandle<()>>,
    /// The armed fallback deadline (`wake_deadline` picks it up).
    pub(super) due: Option<Instant>,
    /// This client's own home when the core runs on this machine (not
    /// `--remote`): a terminal of the core's machine there is not asked.
    /// `None` turns the home rule off; it is never looked up remotely.
    pub(super) home: Option<String>,
}

impl BranchProbe {
    pub(super) fn new() -> Self {
        let (tx, req_rx) = mpsc::channel(8);
        let (res_tx, rx) = mpsc::channel(64);
        BranchProbe {
            checks: HashMap::new(),
            answers: HashMap::new(),
            tx,
            req_rx: Some(req_rx),
            res_tx,
            rx,
            task: None,
            due: None,
            home: None,
        }
    }

    /// Starts the worker on `open`, once.
    pub(super) fn start(&mut self, open: OpenRpc) {
        if let Some(requests) = self.req_rx.take() {
            self.stop();
            self.task = Some(spawn_worker(open, requests, self.res_tx.clone()));
        }
    }

    pub(super) fn stop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl App {
    /// Drop what left, queue the folders whose answer could have changed
    /// and arm the fallback. Runs on every publish and on the armed
    /// deadline, never per frame.
    pub(super) fn tick_branch(&mut self, now: Instant) {
        let enabled = workspace_branch::enabled(&self.view.features);
        // Each eligible terminal's folder, busy edge and turn now.
        let live: HashMap<String, (String, bool, u64)> = if enabled {
            self.view
                .inventory
                .terminals()
                .values()
                .filter(|term| workspace_branch::eligible(term))
                .filter_map(|term| {
                    let cwd = workspace_branch::folder(term)?.to_owned();
                    if self.at_home(&term.address, &cwd) {
                        // Blank like the Herdr app, and never asked.
                        return None;
                    }
                    let state = (cwd, workspace_branch::busy(term), term.turn);
                    Some((term.address.clone(), state))
                })
                .collect()
        } else {
            HashMap::new()
        };
        let before = self.branch.answers.len();
        self.branch
            .checks
            .retain(|address, _| live.contains_key(address));
        self.branch
            .answers
            .retain(|address, _| live.contains_key(address));
        if self.branch.answers.len() < before && self.apply_branch_overlay() {
            self.sched.mark_dirty(now);
        }
        if !enabled
            || self.branch.req_rx.is_some()
            || !matches!(self.view.link, Link::Online)
            || !matches!(self.view.rpc, Link::Online)
        {
            self.branch.due = None;
            return;
        }
        let mut asks = BTreeSet::new();
        let mut asked = Vec::new();
        for (address, (cwd, busy, turn)) in &live {
            let last = self.branch.checks.get(address);
            if workspace_branch::recheck(last, cwd, (*busy, *turn), now) {
                asks.insert(Ask {
                    machine: crate::project::machine_of(address).map(str::to_owned),
                    cwd: cwd.clone(),
                });
                asked.push(address);
            } else if let Some(last) = self.branch.checks.get_mut(address) {
                // Keep the edges current: the next change compares
                // against now, not against the last ask.
                last.busy = *busy;
                last.turn = last.turn.max(*turn);
            }
        }
        if !asks.is_empty() && self.branch.tx.try_send(asks.into_iter().collect()).is_err() {
            // The worker is behind: try again soon, nothing stamped.
            self.branch.due = Some(now + RETRY);
            return;
        }
        for address in asked {
            let (cwd, busy, turn) = &live[address];
            // A repo stays one (for the fallback) until git says no.
            let repo = self
                .branch
                .checks
                .get(address)
                .filter(|last| last.cwd == *cwd)
                .is_none_or(|last| last.repo);
            let check = Check {
                cwd: cwd.clone(),
                busy: *busy,
                turn: *turn,
                at: now,
                repo,
            };
            self.branch.checks.insert(address.clone(), check);
        }
        self.branch.due = workspace_branch::next_due(&self.branch.checks);
    }

    /// Sets this client's home for the home rule; `None` under `--remote`,
    /// where the core's machine is not this one.
    pub fn set_branch_home(&mut self, home: Option<String>) {
        self.branch.home = home;
    }

    /// A terminal on the core's own machine whose folder is this client's
    /// home, with the core on this machine.
    fn at_home(&self, address: &str, cwd: &str) -> bool {
        crate::project::machine_of(address).is_none()
            && self
                .branch
                .home
                .as_deref()
                .is_some_and(|home| workspace_branch::at_home(cwd, home))
    }

    /// An answer landed: it applies to every terminal still in that
    /// folder on that machine; one that moved on waits for its own.
    pub(super) fn on_branch_reply(&mut self, reply: Reply) {
        let mut changed = false;
        for (address, check) in &mut self.branch.checks {
            if check.cwd != reply.ask.cwd
                || crate::project::machine_of(address) != reply.ask.machine.as_deref()
            {
                continue;
            }
            check.repo = reply.answer.repo;
            if self.branch.answers.get(address) != Some(&reply.answer) {
                self.branch
                    .answers
                    .insert(address.clone(), reply.answer.clone());
                changed = true;
            }
        }
        self.branch.due = workspace_branch::next_due(&self.branch.checks);
        if changed && self.apply_branch_overlay() {
            self.sched.mark_dirty(Instant::now());
        }
    }

    /// Fill each probed workspace's branch, and the name of one that is
    /// named by its folder, from its terminals' answers:
    /// the selected member's, else the first member with an answer (the
    /// rule the core's facts use). A workspace with any member carrying
    /// the core's `repository` keeps the core's value. Returns whether
    /// anything changed.
    pub(super) fn apply_branch_overlay(&mut self) -> bool {
        if !workspace_branch::enabled(&self.view.features) {
            return false;
        }
        let mut changed = false;
        let selected = self.focused.as_deref();
        for endpoint in &mut self.projection.endpoints {
            let endpoint_id = match &endpoint.endpoint_id {
                crate::chrome::snapshot::ClientEndpointId::Local => String::new(),
                crate::chrome::snapshot::ClientEndpointId::Remote(name) => name.clone(),
            };
            let Some(snapshot) = endpoint.snapshot.as_deref_mut() else {
                continue;
            };
            for workspace in &mut snapshot.workspaces {
                if core_facts(&self.view, &snapshot.panes, &workspace.workspace_id) {
                    continue;
                }
                // A space made here that no one named is named for the
                // repository its first terminal works in, as the Herdr v1
                // terminal UI names a workspace: `acme` for a shell in
                // `acme/web`, and in a linked worktree of it.
                if let Some((terminal, folder)) = &workspace.folder_name {
                    let repo = self
                        .branch
                        .answers
                        .get(terminal)
                        .and_then(|answer| answer.worktree.as_ref())
                        .map(|worktree| worktree.repo_name.as_str())
                        .filter(|name| !name.is_empty());
                    let label = repo.unwrap_or(folder);
                    if workspace.label != label {
                        workspace.label = label.to_owned();
                        changed = true;
                    }
                }
                let members: Vec<&str> = snapshot
                    .panes
                    .iter()
                    .filter(|pane| pane.workspace_id == workspace.workspace_id)
                    .map(|pane| pane.pane_id.as_str())
                    .collect();
                let answered = |id: &&str| self.branch.answers.contains_key(*id);
                let pick = selected
                    .filter(|id| members.contains(id))
                    .filter(answered)
                    .or_else(|| members.iter().copied().find(answered));
                let answer = pick.and_then(|id| self.branch.answers.get(id));
                let branch = answer
                    .and_then(|answer| answer.branch.as_deref())
                    .map(crate::sidebar::clean);
                if workspace.branch != branch {
                    workspace.branch = branch;
                    changed = true;
                }
                let ahead_behind = answer.and_then(|answer| answer.ahead_behind);
                if workspace.git_ahead_behind != ahead_behind {
                    workspace.git_ahead_behind = ahead_behind;
                    changed = true;
                }
                let worktree = pick.zip(answer).and_then(|(pane_id, answer)| {
                    let wt = answer.worktree.as_ref()?;
                    let machine = crate::project::machine_of(pane_id).unwrap_or("");
                    Some(crate::chrome::snapshot::ClientShellWorktree {
                        key: format!(
                            "git:{}:{}:{}:{}:{}:{}",
                            endpoint_id.len(),
                            endpoint_id,
                            machine.len(),
                            machine,
                            wt.common_dir.len(),
                            wt.common_dir,
                        ),
                        label: wt.repo_name.clone(),
                        is_linked_worktree: wt.is_linked_worktree,
                    })
                });
                if workspace.worktree != worktree {
                    workspace.worktree = worktree;
                    changed = true;
                }
            }
        }
        if changed {
            self.presentation.refresh_active(&mut self.projection);
        }
        changed
    }
}

/// Whether any member terminal of the workspace carries the core's
/// `repository` facts.
fn core_facts(view: &View, panes: &[ClientShellPane], workspace_id: &str) -> bool {
    panes
        .iter()
        .filter(|pane| pane.workspace_id == workspace_id)
        .any(|pane| {
            view.inventory
                .get(&pane.pane_id)
                .is_some_and(|term| term.repository.is_some())
        })
}
