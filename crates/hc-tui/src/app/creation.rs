//! Create neutral labeled terminals without rewriting the foreign document.
use super::*;
use crate::operations::{Action, Change, Creation, Member, Promotion};
use std::collections::BTreeMap;

fn opaque_id() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
pub(super) fn raw_id(id: &str, kind: &str) -> Option<String> {
    let tail = id.strip_prefix(kind)?.strip_prefix(':')?;
    let (length, raw) = tail.split_once(':')?;
    (raw.len() == length.parse::<usize>().ok()?).then(|| raw.to_owned())
}

/// herdr's spawned-pane contract (src/pty/backend/unix.rs): `HERDR_ENV=1`
/// tells programs a herdr-family client renders the terminal and forwards
/// their OSC 52 to the host clipboard — Codex only emits it then. Terminal
/// programs the TUI starts get the same marker.
pub(super) fn program_env() -> BTreeMap<String, String> {
    BTreeMap::from([("HERDR_ENV".into(), "1".into())])
}

/// The environment variables a custom command gets about the terminal that
/// was focused when its key was pressed (hc-tui's own; herdr defines no
/// source-pane variables). Ids are valid on the machine the command runs
/// on: a remote terminal's `<machine>/` prefix is stripped.
///
/// - `HC_FOCUSED_TERMINAL`: the terminal id, e.g. `t7`.
/// - `HC_FOCUSED_MACHINE`: the machine name, empty for this computer.
/// - `HC_FOCUSED_SPACE` / `HC_FOCUSED_TAB`: its `herdr.space` / `herdr.tab`
///   label values, when it has them.
///
/// Empty when nothing is focused. `HC_TERMINAL_ID` and
/// `HC_TERMINAL_SOCKET` belong to the command's own terminal and are never
/// touched.
pub(super) fn focused_env(
    address: Option<&str>,
    labels: Option<&BTreeMap<String, String>>,
) -> BTreeMap<String, String> {
    let Some(address) = address else {
        return BTreeMap::new();
    };
    let (machine, terminal) = address.split_once('/').unwrap_or(("", address));
    let mut env = BTreeMap::from([
        ("HC_FOCUSED_TERMINAL".to_owned(), terminal.to_owned()),
        ("HC_FOCUSED_MACHINE".to_owned(), machine.to_owned()),
    ]);
    for (name, label) in [
        ("HC_FOCUSED_SPACE", "herdr.space"),
        ("HC_FOCUSED_TAB", "herdr.tab"),
    ] {
        if let Some(value) = labels.and_then(|labels| labels.get(label)) {
            env.insert(name.to_owned(), value.clone());
        }
    }
    env
}

/// `value` as one single-quoted POSIX shell word.
pub(super) fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// `export NAME='value' ...; ` for a `machine.exec` line, which has no
/// environment parameter. Empty when there is nothing to export.
pub(super) fn export_prefix(env: &BTreeMap<String, String>) -> String {
    if env.is_empty() {
        return String::new();
    }
    let assignments = env
        .iter()
        .map(|(name, value)| format!("{name}={}", shell_quote(value)))
        .collect::<Vec<_>>()
        .join(" ");
    format!("export {assignments}; ")
}

impl App {
    /// The variables for a command started now: the focused terminal's.
    pub(super) fn focused_command_env(&self) -> BTreeMap<String, String> {
        let terminal = self
            .focused
            .as_deref()
            .and_then(|id| self.view.inventory.get(id));
        focused_env(
            self.focused.as_deref(),
            terminal.map(|terminal| &terminal.labels),
        )
    }

    /// The structure options every projection and structure read of this
    /// app uses.
    pub(super) fn read_options(&self) -> crate::structure::ReadOptions {
        crate::structure::ReadOptions {
            nest_workers: self.shell.nest_worker_terminals,
        }
    }

    pub(super) fn creation(
        &self,
        vertical: Option<bool>,
        zoomed: bool,
    ) -> Result<Creation, String> {
        self.creation_in(None, vertical, zoomed)
    }

    /// `creation`, in the space and tab of `target` (workspace and tab ids of
    /// the projection) instead of the focused ones. The machine stays the
    /// focused terminal's, which the keep path has checked is the target's:
    /// a folder space has the same id on every machine with that path, so
    /// the machine is never read back from a workspace id. For a new tab
    /// only: its edit is built from the target, never from the focused tab's
    /// layout.
    pub(super) fn creation_in(
        &self,
        target: Option<(&str, &str)>,
        vertical: Option<bool>,
        zoomed: bool,
    ) -> Result<Creation, String> {
        let terminal = self
            .focused
            .as_ref()
            .and_then(|id| self.view.inventory.get(id))
            .ok_or("No focused terminal")?;
        let machine = terminal.address.split_once('/').map(|(m, _)| m);
        let mut terms = self
            .view
            .inventory
            .terminals()
            .values()
            .filter(|t| t.address.split_once('/').map(|(m, _)| m) == machine)
            .collect::<Vec<_>>();
        let opts = self.read_options();
        let own_document = crate::project::layout_document(&self.view).unwrap_or_default();
        if opts.nest_workers {
            // A worker's place depends on which parents exist, so the re-read
            // must list exactly the terminals the projection listed.
            terms.retain(|term| crate::project::projected(term, &own_document.closed));
        }
        let app = self
            .view
            .documents
            .get(&hc_proto::watch::DocKey {
                machine: machine.map(str::to_owned),
                name: "herdr-app".into(),
            })
            .map(|d| d.value.clone())
            .unwrap_or_default();
        let spaces = crate::structure::read_with(&terms, &app, machine, opts);
        let snapshot = &self.projection.snapshot;
        let wanted = match target {
            Some((workspace, _)) => Some(workspace),
            None => snapshot.focused_workspace_id.as_deref(),
        };
        let space = spaces
            .iter()
            .find(|s| Some(s.id.as_str()) == wanted)
            .ok_or("Workspace changed")?;
        let current_tab = match target {
            Some((_, tab)) => tab,
            None => snapshot.focused_tab_id.as_deref().ok_or("No focused tab")?,
        };
        if target.is_some() && !space.tabs.iter().any(|tab| tab.id == current_tab) {
            return Err("Tab changed".into());
        }
        let raw_space = raw_id(&space.id, "space")
            .map(Ok)
            .unwrap_or_else(opaque_id)?;
        let mut labels_by_tab = BTreeMap::new();
        for tab in &space.tabs {
            let suffix = tab
                .id
                .strip_prefix(&format!("{}/", space.id))
                .unwrap_or_default();
            let raw = raw_id(suffix, "tab").map(Ok).unwrap_or_else(opaque_id)?;
            labels_by_tab.insert(crate::project::layout_key(machine, &tab.id), raw);
        }
        let members = space
            .tabs
            .iter()
            .flat_map(|tab| {
                tab.root
                    .terminals()
                    .into_iter()
                    .map(|id| (id, crate::project::layout_key(machine, &tab.id)))
            })
            .filter_map(|(id, tab)| {
                let term = self.view.inventory.get(&id)?;
                Some(Member {
                    terminal: id,
                    tab,
                    labels: term.labels.clone(),
                })
            })
            .collect::<Vec<_>>();
        let promote = members.iter().any(|m| {
            m.labels.get("herdr.space") != Some(&raw_space)
                || m.labels.get("herdr.tab") != labels_by_tab.get(&m.tab)
        });
        let raw_tab = if vertical.is_none() {
            opaque_id()?
        } else {
            labels_by_tab
                .get(&crate::project::layout_key(machine, current_tab))
                .cloned()
                .ok_or("Tab changed")?
        };
        let own_space = format!("space:{}:{raw_space}", raw_space.len());
        let own_tab = format!("{own_space}/tab:{}:{raw_tab}", raw_tab.len());
        let change = vertical.map_or_else(
            || Change::NewTab {
                terminal: String::new(),
                name: String::new(),
            },
            |vertical| Change::Split {
                target: terminal.address.clone(),
                terminal: String::new(),
                vertical,
                zoomed,
            },
        );
        let mut edit = match target {
            Some(_) => self.new_tab_edit(change),
            None => self.layout_edit(change).ok_or("No active layout")?,
        };
        if !promote || vertical.is_none() {
            edit.space = crate::project::layout_key(machine, &own_space);
            edit.tab = crate::project::layout_key(machine, &own_tab);
        }
        // A split and a new tab both open where the focused terminal works
        // now, as the reference's `focused_pane_cwd_in_workspace` — not the
        // folder the space was created in.
        let cwd = terminal
            .foreground
            .as_ref()
            .map(|f| &f.cwd)
            .filter(|s| !s.is_empty())
            .unwrap_or(&terminal.cwd)
            .clone();
        Ok(Creation {
            params: hc_proto::terminal::RunParams {
                on: machine.map(str::to_owned),
                cwd: Some(cwd),
                no_parent: true,
                no_notify: true,
                keep: true,
                rm: true,
                env: program_env(),
                labels: BTreeMap::from([
                    ("herdr.space".into(), raw_space.clone()),
                    ("herdr.tab".into(), raw_tab),
                    ("herdr.seen".into(), "0".into()),
                ]),
                display: self.host_facts.display(),
                ..Default::default()
            },
            edit,
            order: space.tabs.iter().map(|t| t.id.clone()).collect(),
            space_adoption: None,
            report_created: false,
            register_herdr_app: self.shell.register_herdr_app_terminals && vertical.is_none(),
            only_if_empty: None,
            promotion: promote.then(|| {
                let key = crate::project::layout_key(machine, &space.id);
                let proposal = crate::structure::Adoption {
                    machine: machine.map(str::to_owned),
                    space: raw_space,
                    tabs: labels_by_tab,
                    name: if !space.custom_name && crate::structure::is_opaque_id(&space.name) {
                        String::new()
                    } else {
                        space.name.clone()
                    },
                    custom_label: space.custom_name,
                    ..Default::default()
                };
                let stale_tabs = Promotion::stale_tabs(
                    &own_document,
                    &self.view.inventory,
                    machine,
                    &key,
                    &proposal,
                    &members,
                );
                Promotion {
                    key,
                    proposal,
                    members,
                    stale_tabs,
                }
            }),
        })
    }
    /// A brand-new workspace: one terminal, one tab, fresh stable space and
    /// tab identities, and an adoption entry recording its label — the
    /// reference's `Method::WorkspaceCreate` plus its workspace-label write.
    pub(super) fn workspace_creation(&self) -> Result<(Creation, String), String> {
        let machine = self.workspace_action_machine();
        self.workspace_creation_on_machine(machine.as_deref())
    }

    /// The `new workspace` action's machine. A sidebar highlight — the
    /// Navigate/mobile picker's selected row, drawn as the sidebar's
    /// selected workspace — names the machine to create on. Otherwise the
    /// active machine: the focused pane's, or the active endpoint when
    /// nothing is focused.
    fn workspace_action_machine(&self) -> Option<String> {
        if let Some(target) = &self.navigate_target {
            return match &target.endpoint_id {
                crate::chrome::snapshot::ClientEndpointId::Local => None,
                crate::chrome::snapshot::ClientEndpointId::Remote(name) => Some(name.clone()),
            };
        }
        self.focused
            .as_ref()
            .and_then(|id| self.view.inventory.get(id))
            .and_then(|terminal| terminal.address.split_once('/').map(|(m, _)| m.to_owned()))
            .or_else(|| match &self.projection.active_endpoint_id {
                crate::chrome::snapshot::ClientEndpointId::Local => None,
                crate::chrome::snapshot::ClientEndpointId::Remote(name) => Some(name.clone()),
            })
    }

    /// A workspace on `machine` (`None` = this computer), created the way
    /// `workspace_creation` creates one on the active machine. When the
    /// focused terminal already lives on that machine, its live folder
    /// names and places the new workspace; otherwise — a machine the
    /// client has no cwd fact for, including an empty one — the terminal
    /// starts in that machine's home (`on` routes the run) and the label
    /// follows the spawned folder.
    pub(super) fn workspace_creation_on_machine(
        &self,
        machine: Option<&str>,
    ) -> Result<(Creation, String), String> {
        let terminal = self
            .focused
            .as_ref()
            .and_then(|id| self.view.inventory.get(id));
        let focused_machine = terminal.and_then(|t| t.address.split_once('/').map(|(m, _)| m));
        let (cwd, suggested, adoption_name) = match terminal.filter(|_| focused_machine == machine)
        {
            Some(terminal) => {
                let snapshot = &self.projection.snapshot;
                let workspace = snapshot
                    .focused_workspace_id
                    .as_ref()
                    .and_then(|id| snapshot.workspaces.iter().find(|w| &w.workspace_id == id));
                // The reference creates the new workspace where the focused
                // terminal works now (`resolved_new_workspace_cwd_from_tab`);
                // without a live folder, the focused workspace's
                // `new_workspace_cwd` (checkout root, else its folder).
                let live = terminal
                    .foreground
                    .as_ref()
                    .map(|f| f.cwd.clone())
                    .filter(|cwd| !cwd.is_empty());
                let cwd = match (live, workspace) {
                    (Some(live), _) => live,
                    (None, Some(workspace)) if !workspace.new_workspace_cwd.is_empty() => {
                        workspace.new_workspace_cwd.clone()
                    }
                    _ => terminal.cwd.clone(),
                };
                let suggested = suggested_name(&cwd);
                (Some(cwd), suggested.clone(), suggested)
            }
            None => (None, "workspace".to_owned(), String::new()),
        };
        let creation = self.fresh_workspace_creation(machine, cwd, adoption_name)?;
        Ok((creation, suggested))
    }

    /// A brand-new workspace on an explicit checkout path — the worktree
    /// actions (issue #129). The adoption name stays empty so the label
    /// follows the checkout folder and the space nests under its repo by
    /// checkout facts (herdr-app leaves the space unnamed).
    pub(super) fn worktree_workspace_creation(
        &self,
        machine: Option<&str>,
        cwd: &str,
    ) -> Result<Creation, String> {
        self.fresh_workspace_creation(machine, Some(cwd.to_owned()), String::new())
    }

    /// The shared fresh-workspace builder: one terminal, one tab, fresh
    /// stable identities and an adoption recording the label choice.
    fn fresh_workspace_creation(
        &self,
        machine: Option<&str>,
        cwd: Option<String>,
        adoption_name: String,
    ) -> Result<Creation, String> {
        let raw_space = opaque_id()?;
        let raw_tab = opaque_id()?;
        let own_space = format!("space:{}:{raw_space}", raw_space.len());
        let own_tab = format!("{own_space}/tab:{}:{raw_tab}", raw_tab.len());
        let tab_key = crate::project::layout_key(machine, &own_tab);
        let space_key = crate::project::layout_key(machine, &own_space);
        let creation = Creation {
            params: hc_proto::terminal::RunParams {
                on: machine.map(str::to_owned),
                cwd,
                no_parent: true,
                no_notify: true,
                keep: true,
                rm: true,
                env: program_env(),
                labels: BTreeMap::from([
                    ("herdr.space".into(), raw_space.clone()),
                    ("herdr.tab".into(), raw_tab.clone()),
                    ("herdr.seen".into(), "0".into()),
                ]),
                display: self.host_facts.display(),
                ..Default::default()
            },
            edit: crate::operations::Edit {
                tab: tab_key.clone(),
                space: space_key,
                fallback: crate::structure::Tree::pane("pending-created-terminal"),
                incarnations: BTreeMap::new(),
                change: Change::NewTab {
                    terminal: String::new(),
                    name: String::new(),
                },
            },
            promotion: None,
            report_created: false,
            register_herdr_app: self.shell.register_herdr_app_terminals,
            only_if_empty: None,
            space_adoption: Some(crate::structure::Adoption {
                machine: machine.map(str::to_owned),
                space: raw_space,
                tabs: BTreeMap::from([(tab_key, raw_tab)]),
                name: adoption_name,
                custom_label: false,
                ..Default::default()
            }),
            order: Vec::new(),
        };
        Ok(creation)
    }
    pub(super) fn split_pane(&mut self, vertical: bool) {
        match self.creation(Some(vertical), false) {
            Ok(creation) => self.submit_action(Action::Create(Box::new(creation))),
            Err(error) => self.show_notice("Split unavailable", &error),
        }
    }
}

/// The reference's fallback workspace label for a non-checkout cwd: the
/// path's basename, `~` for the home directory, `workspace` otherwise.
pub(crate) fn suggested_name(cwd: &str) -> String {
    let home = std::env::var_os("HOME").map(|h| h.to_string_lossy().into_owned());
    if home.as_deref().is_some_and(|h| !h.is_empty() && h == cwd) {
        return "~".into();
    }
    cwd.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|b| !b.is_empty())
        .unwrap_or("workspace")
        .to_owned()
}
