//! The repository probe worker and the overlay that puts its answers on
//! terminal records. Like the Waiting probe it connects lazily, rides the
//! shared RPC opener and turns itself off quietly on a core without
//! `machine.exec`; a failed probe keeps whatever was known. See
//! `crate::git_probe` for the script and the parse.

use super::waiting_wire::exec_in;
use super::*;
use crate::git_probe::{self, Key};
use hc_proto::client::Client;
use hc_proto::inventory::Inventory;
use hc_proto::terminal::RepositoryFacts;
use hc_proto::watch::{Link, OpenRpc};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// How often a directory is asked again. A branch switch or a new commit
/// shows within this long.
const CADENCE: Duration = Duration::from_secs(10);
/// How soon a tick retries after a full request channel.
const RETRY: Duration = Duration::from_secs(1);

/// What one probe found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Found {
    /// The script's output for a directory inside a repository.
    Repository(String),
    /// The directory is in no repository (or the machine has no Git).
    Nothing,
    /// The call failed or timed out: not evidence either way.
    Failed,
}

/// A probe's answer for one directory.
#[derive(Debug, Clone)]
pub(super) struct Outcome {
    pub key: Key,
    pub found: Found,
}

/// What is known about one directory.
#[derive(Debug, Clone)]
struct Entry {
    /// `None` for a directory in no repository.
    facts: Option<RepositoryFacts>,
    probed_at: Instant,
}

/// The last overlay: `overlaid` is `base` with the facts of `generation`
/// written on it. Kept so an unchanged publish and unchanged facts hand
/// the projection the exact same `Arc` again.
#[derive(Debug, Clone)]
struct Overlay {
    base: Arc<Inventory>,
    generation: u64,
    overlaid: Arc<Inventory>,
}

/// The probe's state on the app.
#[derive(Debug)]
pub(super) struct GitProbe {
    /// Off until the client asks for it (`App::set_git_probe`): an app
    /// built for a test or an embedding probes nothing on its own.
    enabled: bool,
    entries: BTreeMap<Key, Entry>,
    /// Bumped whenever an entry's facts change.
    generation: u64,
    overlay: Option<Overlay>,
    tx: mpsc::Sender<Vec<Key>>,
    res_tx: mpsc::Sender<Outcome>,
    pub(super) rx: mpsc::Receiver<Outcome>,
    /// The worker's request end, until `set_operations` starts it.
    req_rx: Option<mpsc::Receiver<Vec<Key>>>,
    task: Option<tokio::task::JoinHandle<()>>,
    /// The next cadence deadline.
    pub(super) due: Option<Instant>,
}

impl Default for GitProbe {
    fn default() -> Self {
        let (tx, req_rx) = mpsc::channel(4);
        let (res_tx, rx) = mpsc::channel(64);
        GitProbe {
            enabled: false,
            entries: BTreeMap::new(),
            generation: 0,
            overlay: None,
            tx,
            res_tx,
            rx,
            req_rx: Some(req_rx),
            task: None,
            due: None,
        }
    }
}

impl Drop for GitProbe {
    /// A detached worker would keep its `Client` clone alive past the app.
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// The probe worker: one `machine.exec` per directory per cycle, in the
/// directory, on the directory's own machine.
fn spawn_worker(
    open: OpenRpc,
    mut requests: mpsc::Receiver<Vec<Key>>,
    results: mpsc::Sender<Outcome>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut client = None;
        while let Some(keys) = requests.recv().await {
            if client.as_ref().is_none_or(Client::is_closed) {
                client = open().await.ok();
            }
            let Some(conn) = client.clone() else {
                continue;
            };
            // A core without the method has no Git details: say nothing,
            // so the sidebar stays as it is without them.
            if conn.explain_unavailable("machine.exec").is_some() {
                continue;
            }
            for key in keys {
                let found = match exec_in(
                    &conn,
                    &key.machine,
                    &["sh", "-c", git_probe::SCRIPT],
                    &key.cwd,
                )
                .await
                {
                    Some((Some(0), stdout)) => Found::Repository(stdout),
                    Some((Some(git_probe::NOT_A_REPOSITORY), _)) => Found::Nothing,
                    _ => Found::Failed,
                };
                if results.send(Outcome { key, found }).await.is_err() {
                    return;
                }
            }
        }
    })
}

impl App {
    /// `set_operations` also starts the repository probe; a restart
    /// aborts the previous task first.
    pub(super) fn start_git_probe(&mut self, open: OpenRpc) {
        if let Some(requests) = self.git.req_rx.take() {
            if let Some(task) = self.git.task.take() {
                task.abort();
            }
            self.git.task = Some(spawn_worker(open, requests, self.git.res_tx.clone()));
        }
    }

    /// Turn the repository probe on or off. Off drops what was known, so
    /// the next reconcile shows records exactly as the core sent them.
    pub fn set_git_probe(&mut self, enabled: bool) {
        self.git.enabled = enabled;
        if !enabled && !self.git.entries.is_empty() {
            self.git.entries.clear();
            self.git.generation += 1;
        }
    }

    /// The inventory as the watcher published it — before this client's
    /// own facts were written on it.
    fn git_base(&self) -> Arc<Inventory> {
        match &self.git.overlay {
            Some(overlay) if Arc::ptr_eq(&overlay.overlaid, &self.view.inventory) => {
                Arc::clone(&overlay.base)
            }
            _ => Arc::clone(&self.view.inventory),
        }
    }

    /// Write the known facts on every record that has none of its own.
    /// Runs before anything reads the published view, so the projection,
    /// its caches and every menu see one inventory.
    pub(super) fn apply_git_overlay(&mut self) {
        let base = self.git_base();
        if let Some(overlay) = &self.git.overlay
            && Arc::ptr_eq(&overlay.base, &base)
            && overlay.generation == self.git.generation
        {
            self.view.inventory = Arc::clone(&overlay.overlaid);
            return;
        }
        let mut overlaid: Option<Inventory> = None;
        for (address, term) in base.terminals() {
            let Some(facts) = git_probe::key_of(term)
                .and_then(|key| self.git.entries.get(&key))
                .and_then(|entry| entry.facts.as_ref())
            else {
                continue;
            };
            overlaid
                .get_or_insert_with(|| (*base).clone())
                .set_repository(address, Some(facts.clone()));
        }
        let overlaid = overlaid.map_or_else(|| Arc::clone(&base), Arc::new);
        self.view.inventory = Arc::clone(&overlaid);
        self.git.overlay = Some(Overlay {
            base,
            generation: self.git.generation,
            overlaid,
        });
    }

    /// Forget directories no terminal is in, queue the ones that are due
    /// and arm the next cadence deadline. Runs on every publish and every
    /// armed deadline.
    pub(super) fn tick_git(&mut self, now: Instant) {
        if !self.git.enabled {
            self.git.due = None;
            return;
        }
        let base = self.git_base();
        let wanted: BTreeSet<Key> = base
            .terminals()
            .values()
            .filter_map(git_probe::key_of)
            .collect();
        // No record uses a dropped entry any more, so the overlay is
        // unchanged; only the bookkeeping shrinks.
        self.git.entries.retain(|key, _| wanted.contains(key));
        // Without a started worker or a live pair of lanes, nothing
        // probes and nothing re-arms.
        if self.git.req_rx.is_some()
            || !matches!(self.view.link, Link::Online)
            || !matches!(self.view.rpc, Link::Online)
        {
            self.git.due = None;
            return;
        }
        let due: Vec<Key> = wanted
            .into_iter()
            .filter(|key| {
                self.git
                    .entries
                    .get(key)
                    .is_none_or(|entry| now.duration_since(entry.probed_at) >= CADENCE)
            })
            .collect();
        if !due.is_empty() && self.git.tx.try_send(due.clone()).is_err() {
            // A full queue means cycles are still in flight.
            self.git.due = Some(now + RETRY);
            return;
        }
        for key in due {
            // Queued: the cadence starts now, whatever the worker's run
            // time. A first probe records "nothing known yet".
            self.git
                .entries
                .entry(key)
                .and_modify(|entry| entry.probed_at = now)
                .or_insert(Entry {
                    facts: None,
                    probed_at: now,
                });
        }
        self.git.due = self.git_next_due();
    }

    fn git_next_due(&self) -> Option<Instant> {
        self.git
            .entries
            .values()
            .map(|entry| entry.probed_at + CADENCE)
            .min()
    }

    /// The id facts from `machine` are grouped under: the core that owns
    /// the directory, so two machines' repositories never merge.
    fn git_core_id(&self, machine: Option<&str>) -> String {
        match machine {
            None => self
                .view
                .core
                .as_ref()
                .map_or_else(|| "local".to_owned(), |core| core.id.clone()),
            Some(name) => self
                .view
                .machines
                .iter()
                .flatten()
                .find(|view| view.name == name)
                .map_or_else(|| format!("machine:{name}"), |view| view.id.clone()),
        }
    }

    /// An answer landed. Changed facts are written on the records and the
    /// view is reconciled like a publish; a failed probe changes nothing.
    pub(super) fn on_git_result(&mut self, outcome: Outcome) {
        let facts = match outcome.found {
            Found::Failed => return,
            Found::Nothing => None,
            Found::Repository(stdout) => {
                let core_id = self.git_core_id(outcome.key.machine.as_deref());
                match git_probe::parse(&stdout, &core_id, &outcome.key.cwd) {
                    Some(facts) => Some(facts),
                    // Not the script's output: no evidence.
                    None => return,
                }
            }
        };
        // An entry that was pruned while the probe ran is not revived.
        let Some(entry) = self.git.entries.get_mut(&outcome.key) else {
            return;
        };
        if entry.facts == facts {
            return;
        }
        entry.facts = facts;
        self.git.generation += 1;
        self.reconcile_published_view();
        self.sched.mark_dirty(Instant::now());
    }
}
