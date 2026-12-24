//! Bounded, owned RPC work. Only CAS conflicts rebase and retry; ambiguous
//! writes and terminal creation are never automatically replayed.
mod adoption;
mod default_workspace;
mod edit;
mod herdr_app;
mod hibernate;
pub mod import;
mod keep;
mod rebase;
mod rpc;
mod rpc_actions;
mod worktree;
mod worktree_submodules;

use crate::structure::Document;
pub use edit::{Change, Edit, LocalLayoutEffect, tab_key};
use hc_proto::{terminal::RunParams, watch::OpenRpc};
use std::collections::{BTreeMap, BTreeSet};
use tokio::{sync::mpsc, task::JoinHandle};

#[derive(Clone)]
pub struct Creation {
    pub params: RunParams,
    pub edit: Edit,
    pub promotion: Option<Promotion>,
    /// Adoption written for a brand-new workspace: records its stable
    /// identity and chosen label. `None` for creates inside existing spaces.
    pub space_adoption: Option<crate::structure::Adoption>,
    pub order: Vec<String>,
    /// Report the spawned terminal on `Written.created` — the `pane`
    /// command tracks it as an overlay that restores on exit.
    pub report_created: bool,
    /// Opt-in: register newly created spaces and single-terminal tabs in `herdr-app`.
    pub register_herdr_app: bool,
    /// Set for the default workspace of an empty core: the terminals seen when
    /// it was found empty. The create stands down when another client is first.
    pub only_if_empty: Option<BTreeMap<String, u64>>,
}

#[derive(Clone)]
pub struct Promotion {
    pub key: String,
    pub proposal: crate::structure::Adoption,
    pub members: Vec<Member>,
    /// Proposed tab-layout keys whose stored raw mapping belonged to a live
    /// terminal outside this batch at construction time. Agreement overwrites
    /// only while the stored mapping is still that exact raw value; every
    /// other concurrent or stored mapping keeps winning.
    pub stale_tabs: BTreeMap<String, String>,
}

impl Promotion {
    /// The proposed tab keys and stored raw values that were stale under the
    /// stored adoption at construction time: each raw tab is carried by a
    /// live terminal of the same machine outside `members`. Finished
    /// terminals, other machines and members of the current batch never make
    /// a key stale.
    pub(crate) fn stale_tabs(
        document: &Document,
        inventory: &hc_proto::inventory::Inventory,
        machine: Option<&str>,
        key: &str,
        proposal: &crate::structure::Adoption,
        members: &[Member],
    ) -> BTreeMap<String, String> {
        let Some(stored) = document.adoptions.get(key) else {
            return BTreeMap::new();
        };
        let members = members
            .iter()
            .map(|member| member.terminal.as_str())
            .collect::<BTreeSet<_>>();
        proposal
            .tabs
            .keys()
            .filter_map(|key| {
                let raw = stored.tabs.get(key)?;
                let stale = inventory.terminals().values().any(|terminal| {
                    terminal.state == "live"
                        && terminal.address.split_once('/').map(|(machine, _)| machine) == machine
                        && !members.contains(terminal.address.as_str())
                        && terminal.labels.get("herdr.tab") == Some(raw)
                });
                stale.then(|| (key.clone(), raw.clone()))
            })
            .collect()
    }
}

#[derive(Clone)]
pub struct Member {
    pub terminal: String,
    pub tab: String,
    pub labels: BTreeMap<String, String>,
}

pub enum Action {
    Edit(Edit),
    Create(Box<Creation>),
    Close {
        terminals: Vec<(String, u64)>,
        memberships: BTreeMap<String, (String, String)>,
        fallback: BTreeMap<String, crate::structure::TabLayout>,
        next: Option<String>,
    },
    RenamePane {
        terminal: String,
        created_ms: u64,
        name: String,
    },
    /// Persist a workspace label in the owned document's adoptions. `key` is
    /// the workspace's pre-canonical layout key; the proposal preserves the
    /// space's stable identity and only the name fields are overwritten.
    RenameSpace {
        key: String,
        proposal: crate::structure::Adoption,
    },
    /// Machine management RPCs — no foreign document is touched. The
    /// reference TUI has no machine dialogs (parity.md).
    Machine(MachineOp),
    /// Agent-menu operations — hc-tui extensions (parity.md). Each
    /// verifies the terminal's incarnation (`created_ms`) before acting,
    /// like `Close`.
    SendLine {
        terminal: String,
        created_ms: u64,
        text: String,
    },
    Interrupt {
        terminal: String,
        created_ms: u64,
    },
    Keep {
        terminal: String,
        created_ms: u64,
    },
    /// herdr-app's park: drop the `herdr.space`/`herdr.tab` placement
    /// labels, then `terminal.keep keep=false`.
    Park {
        terminal: String,
        created_ms: u64,
    },
    Kill {
        terminal: String,
        created_ms: u64,
        /// Popup teardown can lose the race to the core's `rm` cleanup.
        allow_gone: bool,
    },
    /// Stop the agent running in the pane's shell and note on the
    /// terminal how to resume it (`crate::hibernate`). `force` hibernates
    /// an agent that is working or waiting for an answer.
    Hibernate {
        terminal: String,
        created_ms: u64,
        force: bool,
    },
    /// Type a hibernated pane's resume command into its shell.
    Wake {
        terminal: String,
        created_ms: u64,
    },
    /// `machine.exec` — the `type = "shell"` custom command. Fire and
    /// report; the line runs in that machine's shell.
    Exec {
        line: String,
        machine: Option<String>,
    },
    /// `terminal.run` for the floating popup — the terminal is labeled
    /// `hc-tui.popup` so the projection keeps it out of the sidebar.
    RunPopup {
        params: RunParams,
    },
    /// Peek keep-as-tab: label the terminal into a fresh tab of the space,
    /// CAS the layout, then `terminal.keep keep=true` — herdr-app's
    /// `terminal.keep` from the peek bar (Apache-2.0 semantics). With a
    /// `promotion` (a hidden worker kept into a folder space) the space's
    /// adoption is agreed first and the terminal is labelled with the agreed
    /// identity; see `keep::run`.
    PeekKeep {
        edit: Edit,
        terminal: String,
        created_ms: u64,
        labels: BTreeMap<String, String>,
        order: Vec<String>,
        promotion: Option<Box<Promotion>>,
    },
    /// Drop a dead terminal out of the layout: the `pane` command's
    /// overlay restore (reference `restore_overlay_after_exit`).
    Forget {
        terminal: String,
        created_ms: u64,
    },
    /// `terminal.put` — the R9 image-paste upload: write the image next
    /// to the terminal so the returned path can be pasted into it.
    /// `bytes` is the raw image; the incarnation check matches
    /// `Kill`/`SendLine`. `pieces` asks for the acknowledged
    /// `put_begin`/`put_chunk`/`put_finish` path, used when the core
    /// advertises `put_chunks` and the image crosses an SSH link.
    PutImage {
        terminal: String,
        created_ms: u64,
        name: String,
        bytes: Vec<u8>,
        pieces: bool,
    },
    /// Read-only git facts for a worktree overlay (issue #129), on the
    /// workspace's machine through `machine.exec`. `home` is this
    /// client's home when the core runs on this machine; `None` probes
    /// the machine's own home.
    WorktreePrepare {
        kind: WorktreeKind,
        workspace_id: String,
        machine: Option<String>,
        folder: String,
        directory: String,
        home: Option<String>,
    },
    /// `git worktree add`: an existing branch is checked out, a new one
    /// starts from `HEAD`. The caller opens the workspace on success.
    WorktreeAdd {
        machine: Option<String>,
        repo_root: String,
        path: String,
        branch: String,
    },
    /// The remove safety re-checks (status, submodules, lock) alone, on
    /// the confirm and before the space's terminals close (herdr-app's
    /// order). `dirty_at_open`/`unpushed_at_open` are the consent shown.
    WorktreeRecheck {
        machine: Option<String>,
        repo_root: String,
        path: String,
        consent: RemoveConsent,
    },
    /// `git worktree remove` after the space's terminals exited: the
    /// herdr-app safety re-checks (status, submodules, lock) run first,
    /// then the removal keeps the branch. `consent` is what the overlay
    /// showed.
    WorktreeRemove {
        machine: Option<String>,
        repo_root: String,
        path: String,
        force: bool,
        consent: RemoveConsent,
    },
}

/// What the remove confirmation showed. A re-check that finds more risk
/// than this asks for consent again instead of removing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoveConsent {
    pub dirty: bool,
    pub unpushed: Vec<String>,
    /// How many initialized submodules the checkout had; git forces
    /// their removal.
    pub submodules: usize,
}

/// Which worktree overlay a prepare step feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeKind {
    New,
    Open,
    Remove,
}

/// The facts a worktree overlay opens with. `entries` carries the
/// porcelain list for `Open`; `dirty`/`locked`/`unpushed` the remove
/// safety checks (herdr-app `defaults/mods/worktree/main.js`).
pub struct WorktreePrep {
    pub kind: WorktreeKind,
    pub facts: crate::worktree::RepoFacts,
    /// The configured worktrees root, tilde-expanded on the machine.
    pub directory: String,
    pub entries: Vec<crate::worktree::WorktreeEntry>,
    pub dirty: bool,
    pub locked: Option<String>,
    pub unpushed: Vec<String>,
    /// Initialized submodules; git forces their removal.
    pub submodules: usize,
}

/// What a store request produced. `Written` carries the confirmed layout
/// version like before; `Ran` reports a created terminal's address and
/// its `created_ms` — the incarnation the owner-gone kill matches.
pub enum Outcome {
    Written(Box<Written>),
    Ran(String, u64),
    Done,
    /// A `terminal.put` landed: the terminal it wrote beside plus the
    /// path the core returned.
    Put {
        terminal: String,
        path: String,
    },
    /// A `machine.connect` succeeded on `core`; the UI uses this to trigger
    /// an immediate `machine.list` refresh when still viewing the same core.
    MachineConnected {
        core: String,
    },
    /// Worktree prepare facts landed; `core` fences a reconnect like
    /// `Written`.
    WorktreePrepared {
        core: String,
        workspace_id: String,
        prep: Box<WorktreePrep>,
    },
    /// The checkout exists; the caller opens a workspace on `path`.
    WorktreeAdded {
        core: String,
        path: String,
        machine: Option<String>,
    },
    /// The remove re-checks passed: the caller may close the terminals.
    WorktreeRemoveChecked {
        core: String,
    },
    /// The checkout was removed; the branch stays.
    WorktreeRemoved {
        core: String,
    },
    /// Risk appeared since the remove overlay opened: the caller shows
    /// the new warnings and asks for consent again (herdr-app's
    /// "It changed since this opened").
    WorktreeRemoveChanged {
        core: String,
        dirty: bool,
        unpushed: Vec<String>,
        submodules: usize,
    },
}

#[cfg(test)]
impl Outcome {
    /// Test shortcut for the common `Written` expectation.
    pub(crate) fn unwrap_written(self) -> Written {
        match self {
            Self::Written(written) => *written,
            _ => panic!("expected a Written outcome"),
        }
    }
}

pub enum MachineOp {
    Add { target: String },
    Connect { machine: String },
    Rename { machine: String, new_name: String },
    Remove { machine: String },
}

pub struct Request {
    pub core: String,
    pub action: Action,
}

pub struct Written {
    pub core: String,
    pub document: Document,
    pub version: u64,
    /// The terminal a `Create` spawned, when the creation asked for it
    /// (`keys.command` type="pane" tracks it as the overlay pane).
    pub created: Option<String>,
    /// Local focus and geometry intention produced by this operation.
    pub local_effect: LocalLayoutEffect,
    /// Non-fatal warning when post-creation `herdr-app` registration could not run.
    pub herdr_app_warning: Option<String>,
}

pub struct Store {
    send: mpsc::Sender<Request>,
    pub results: mpsc::Receiver<Result<Outcome, String>>,
    task: JoinHandle<()>,
}

/// The per-action deadline: `PutImage` pushes up to ~11 MB of base64
/// through the link, so it borrows the protocol call-timeout scale
/// (hc-proto's `CALL_TIMEOUT` = 120 s) instead of the interactive
/// default. `WorktreeAdd` checks out a whole tree on the machine.
/// ceiling: the store runs one action at a time, so a slow checkout
/// queues other actions behind it; the upgrade path is a dedicated
/// worktree lane like the branch probe's.
fn action_deadline(action: &Action) -> std::time::Duration {
    match action {
        Action::Create(creation) if creation.register_herdr_app => {
            std::time::Duration::from_secs(20)
        }
        Action::PutImage { .. } => std::time::Duration::from_secs(120),
        Action::WorktreeAdd { .. } => std::time::Duration::from_secs(130),
        Action::WorktreePrepare { .. } => std::time::Duration::from_secs(30),
        Action::WorktreeRecheck { .. } => std::time::Duration::from_secs(30),
        Action::WorktreeRemove { .. } => std::time::Duration::from_secs(180),
        _ => std::time::Duration::from_secs(15),
    }
}

impl Store {
    pub fn new(open: OpenRpc) -> Self {
        let (send, mut receive) = mpsc::channel::<Request>(16);
        let (result, results) = mpsc::channel(16);
        let task = tokio::spawn(async move {
            let mut client = None;
            while let Some(request) = receive.recv().await {
                let work = tokio::time::timeout(
                    action_deadline(&request.action),
                    rpc::run(&open, &mut client, request),
                )
                .await
                .unwrap_or_else(|_| {
                    Err("Action timed out; its outcome may be unknown. It was not replayed.".into())
                });
                if work.is_err() {
                    client = None;
                }
                if result.send(work).await.is_err() {
                    break;
                }
            }
        });
        Self {
            send,
            results,
            task,
        }
    }

    pub fn submit(&self, request: Request) -> Result<(), String> {
        self.send
            .try_send(request)
            .map_err(|_| "Actions are busy; try again after the pending action finishes".into())
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod action_tests;

#[cfg(test)]
mod machine_tests;

#[cfg(test)]
mod creation_tests;

#[cfg(test)]
mod herdr_app_tests;

#[cfg(test)]
mod ratio_tests;

#[cfg(test)]
mod rebase_tests;

#[cfg(test)]
mod keep_tests;

#[cfg(test)]
mod import_tests;

#[cfg(test)]
mod hibernate_tests;
