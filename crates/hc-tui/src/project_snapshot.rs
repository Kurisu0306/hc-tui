// Derived from herdr src/app/api_helpers.rs (Apache-2.0).
use super::*;

/// Build one endpoint's snapshot from the `spaces` `structure::read` made of
/// its terminals — the incremental cache reuses one endpoint's output while
/// focus or the `hc-tui` layout document changes around it. `selected` is
/// the globally selected terminal address; focus ids only land on this
/// snapshot when they belong to this endpoint.
pub(super) fn structured_snapshot_from_spaces(
    spaces: &[crate::structure::Space],
    terms: &[&Terminal],
    selected: Option<&str>,
    generation: u64,
    revision: u64,
    own: &crate::structure::Document,
    machine: Option<&str>,
) -> (
    ClientShellSnapshot,
    BTreeMap<String, crate::structure::TabLayout>,
) {
    let term_by_id = terms
        .iter()
        .copied()
        .map(|t| (t.address.as_str(), t))
        .collect::<BTreeMap<_, _>>();
    let mut workspaces = Vec::new();
    let mut tabs = Vec::new();
    let mut panes = Vec::new();
    let mut agents = Vec::new();
    let mut agent_order = Vec::new();
    let mut layouts = BTreeMap::new();
    for (index, space) in spaces.iter().enumerate() {
        let number = index + 1;
        let workspace_id = &space.id;
        let mut ordered = space.tabs.iter().collect::<Vec<_>>();
        if let Some(order) = own.order.get(&layout_key(machine, workspace_id)) {
            ordered.sort_by_key(|tab| {
                order
                    .iter()
                    .position(|id| id == &tab.id)
                    .unwrap_or(usize::MAX)
            });
        }
        let mut tab_ids = Vec::new();
        let mut workspace_status = AgentStatus::Unknown;
        let mut workspace_priority = 0u8;
        for (tab_number, tab) in (1usize..).zip(ordered) {
            let tab_id = tab.id.clone();
            let stored = own.tabs.get(&layout_key(machine, &tab_id));
            let membership = tab
                .root
                .terminals()
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>();
            let mut root = stored
                .and_then(|l| l.root.as_ref())
                .and_then(|r| r.retain(&|id| membership.contains(id)))
                .unwrap_or_else(|| tab.root.clone());
            let present = root
                .terminals()
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>();
            let missing = tab
                .root
                .terminals()
                .into_iter()
                .filter(|id| !present.contains(id))
                .collect::<Vec<_>>();
            if let Some(added) = crate::structure::Tree::balanced(&missing, false) {
                root = crate::structure::Tree::split(root, added, false, 0.5);
            }
            if !root.valid() {
                root = crate::structure::Tree::balanced(&root.terminals(), false)
                    .expect("nonempty membership");
            }
            let tab_members = root
                .terminals()
                .into_iter()
                .filter_map(|id| term_by_id.get(id.as_str()).copied())
                .collect::<Vec<_>>();
            let name = stored.and_then(|l| l.name.as_deref()).unwrap_or(&tab.name);
            let tab_label = if name.is_empty() {
                live_tab_title(&tab_members)
                    .or_else(|| running_job(&tab_members))
                    .unwrap_or_else(|| tab_number.to_string())
            } else {
                clean(name)
            };
            let custom_label = stored
                .and_then(|l| l.name.as_ref())
                .map_or(tab.custom_name, |name| !name.is_empty());
            let members = root.terminals();
            let focused = selected
                .filter(|id| members.iter().any(|t| t == id))
                .map(str::to_owned)
                .or_else(|| {
                    stored
                        .and_then(|l| l.focused.clone())
                        .filter(|id| members.contains(id))
                })
                .or_else(|| members.first().cloned());
            let zoomed = stored
                .and_then(|l| l.zoomed.as_ref())
                .filter(|id| members.contains(id))
                .and_then(|_| focused.clone());
            layouts.insert(
                tab_id.clone(),
                crate::structure::TabLayout {
                    root: Some(root),
                    focused,
                    zoomed: zoomed.clone(),
                    name: stored.and_then(|l| l.name.clone()),
                    ..Default::default()
                },
            );
            tab_ids.push(tab_id.clone());
            let mut tab_status = AgentStatus::Unknown;
            let mut tab_priority = 0u8;
            for term in &tab_members {
                let selection = agent_record(term, agent_status_from_word);
                let status = selection.map_or(AgentStatus::Unknown, |record| record.state);
                let priority = status_priority(status);
                if priority > tab_priority {
                    tab_priority = priority;
                    tab_status = status;
                }
                let focused = selected == Some(term.address.as_str());
                panes.push(ClientShellPane {
                    pane_id: term.address.clone(),
                    workspace_id: workspace_id.clone(),
                    tab_id: tab_id.clone(),
                    // Source pane_metadata uses terminal.manual_label;
                    // names and reported/OSC titles are separate fields.
                    label: term
                        .labels
                        .get("herdr.title")
                        .map(|label| clean(label))
                        .filter(|label| !label.is_empty()),
                    cwd: Some(clean(&term.cwd)),
                    foreground_cwd: term.foreground.as_ref().map(|fg| clean(&fg.cwd)),
                    focused,
                    right_click_passthrough: false,
                });
                if is_agent(term) {
                    agents.push(worker_rows::agent_row(
                        term,
                        workspace_id,
                        &tab_id,
                        selection,
                        focused,
                        false,
                    ));
                    agent_order.push(term.address.clone());
                }
                worker_rows::worker_agents(
                    space,
                    &term.address,
                    (workspace_id, &tab_id),
                    &term_by_id,
                    &mut agents,
                    &mut agent_order,
                );
            }
            if tab_priority > workspace_priority {
                workspace_priority = tab_priority;
                workspace_status = tab_status;
            }
            tabs.push(ClientShellTab {
                tab_id: tab_id.clone(),
                workspace_id: workspace_id.clone(),
                number: tab_number,
                label: tab_label.clone(),
                custom_label,
                zoomed: zoomed.is_some(),
                focused: tab_members
                    .iter()
                    .any(|t| selected == Some(t.address.as_str())),
                agent_status: tab_status,
            });
        }
        let first_tab = tab_ids.first().cloned().unwrap_or_default();
        let members = space
            .tabs
            .iter()
            .flat_map(|tab| tab.root.terminals())
            .collect::<Vec<_>>();
        let facts = selected
            .filter(|id| members.iter().any(|member| member == id))
            .and_then(|id| term_by_id.get(id))
            .and_then(|term| term.repository.as_ref())
            .or_else(|| {
                members
                    .iter()
                    .filter_map(|id| term_by_id.get(id.as_str()))
                    .find_map(|term| term.repository.as_ref())
            });
        let cwd = clean(
            facts
                .and_then(|facts| facts.checkout.as_ref())
                .map_or(space.folder.as_str(), |checkout| {
                    checkout.repo_root.as_str()
                }),
        );
        // A rename stores the label under the workspace's own layout key
        // (including cwd-grouped spaces, whose identity never maps through
        // `space:N:`); a promotion key still matches by space identity.
        // Adoptions now also override foreign (herdr-app) labels — that is
        // how rename works on app-owned workspaces.
        let adopted = own
            .adoptions
            .get(&layout_key(machine, workspace_id))
            .or_else(|| {
                own.adoptions.values().find(|a| {
                    a.machine.as_deref() == machine
                        && format!("space:{}:{}", a.space.len(), a.space) == *workspace_id
                })
            });
        let checkout = facts.and_then(repository::checkout);
        let worktree = checkout
            .as_ref()
            .filter(|checkout| !checkout.is_bare)
            .map(|checkout| ClientShellWorktree {
                key: checkout.repository_key.clone(),
                label: checkout.repo_name.clone(),
                is_linked_worktree: checkout.is_linked_worktree,
            });
        let (label, folder_of) = space_label(space, adopted, facts, &members, &term_by_id);
        let label = clean(label);
        workspaces.push(ClientShellWorkspace {
            workspace_id: workspace_id.clone(),
            active_tab_id: tabs
                .iter()
                .find(|t| t.focused && t.workspace_id == *workspace_id)
                .map(|t| t.tab_id.clone())
                .or_else(|| {
                    own.active
                        .get(&layout_key(machine, workspace_id))
                        .and_then(|saved| {
                            tab_ids.iter().find(|id| layout_key(machine, id) == *saved)
                        })
                        .cloned()
                })
                .unwrap_or(first_tab),
            new_workspace_cwd: cwd,
            number,
            folder_name: folder_of.map(|terminal| (terminal.to_owned(), label.clone())),
            label,
            custom_label: adopted.map_or(space.custom_name, |a| a.custom_label),
            branch: facts
                .filter(|facts| facts.state == "ready")
                .and_then(|facts| facts.branch.as_deref())
                .map(clean),
            git_ahead_behind: facts.and_then(repository::counts),
            tokens: Vec::new(),
            checkout,
            worktree,
            focused: panes
                .iter()
                .any(|p| p.workspace_id == *workspace_id && p.focused),
            agent_status: workspace_status,
        });
    }

    let focused_pane_id = selected
        .filter(|address| panes.iter().any(|p| p.pane_id == *address))
        .map(str::to_string);
    let focused_workspace_id = focused_pane_id.as_ref().and_then(|id| {
        panes
            .iter()
            .find(|p| &p.pane_id == id)
            .map(|p| p.workspace_id.clone())
    });
    let focused_tab_id = focused_pane_id.as_ref().and_then(|id| {
        panes
            .iter()
            .find(|p| &p.pane_id == id)
            .map(|p| p.tab_id.clone())
    });

    (
        ClientShellSnapshot {
            boot_id: generation.to_string(),
            revision,
            focused_workspace_id,
            focused_tab_id,
            focused_pane_id,
            tab_bar_right: Vec::new(),
            tab_bar_right_separator: String::new(),
            agent_order,
            agent_view_label: None,
            workspaces,
            tabs,
            panes,
            agents,
            commands: Vec::new(),
        },
        layouts,
    )
}

/// The title an unnamed tab shows, as the Herdr app's tab bar does: the
/// live title of the tab's lead agent (its first live reporter), with
/// the activity glyph stripped. `None` when the tab has no agent or its
/// title says nothing beyond the program (empty, a path, `user@host`,
/// the program's own name), so the caller falls back to [`running_job`].
fn live_tab_title(members: &[&Terminal]) -> Option<String> {
    let lead = members.iter().find(|term| is_agent(term))?;
    let title = crate::chrome::title_text::stripped_terminal_title(&clean(&lead.title))?;
    let lower = title.to_lowercase();
    let program_names = lead
        .status
        .as_ref()
        .map(|status| status.app.to_lowercase())
        .into_iter()
        .chain(lead.foreground.as_ref().map(|fg| fg.name.to_lowercase()));
    let telling = !title.starts_with(['~', '/'])
        && !title.contains('@')
        && title != lead.address
        && !program_names.into_iter().any(|name| name == lower);
    telling.then_some(title)
}

/// The job an unnamed tab shows when no agent title names it, as the Herdr
/// app's tab bar does (`zsh`, `vim`, `claude`): the program in the
/// foreground of the tab's first live terminal, by the name it was started
/// under — `argv[0]`'s basename, a login shell's leading `-` dropped.
/// The process name is only the fallback: macOS reports some programs'
/// process name as their version (Claude Code shows as `2.1.330`). `None`
/// when no live terminal reports a foreground, so the caller keeps the
/// tab number.
fn running_job(members: &[&Terminal]) -> Option<String> {
    let foreground = members
        .iter()
        .find(|term| term.state == "live")?
        .foreground
        .as_ref()?;
    let started_as = foreground.argv.first().map(|arg0| {
        arg0.rsplit('/')
            .next()
            .unwrap_or(arg0)
            .trim_start_matches('-')
    });
    started_as
        .filter(|name| !name.is_empty())
        .or_else(|| Some(foreground.name.as_str()).filter(|name| !name.is_empty()))
        .map(clean)
}

/// A workspace's row label. A name someone chose wins. An automatic name —
/// an unnamed Herdr-app space, or an adoption recorded without a chosen
/// name (a new workspace that kept its suggested label, a promoted unnamed
/// space) — follows where the space's first terminal works now, like the
/// reference's `display_name_from_terminals`, instead of keeping the folder
/// it was created in.
///
/// The second value is the terminal whose folder names the space, for a
/// space made here: its repository may name it instead
/// (`App::apply_branch_overlay`). An app space never does — the app shows
/// the folder.
fn space_label<'a>(
    space: &'a crate::structure::Space,
    adopted: Option<&'a crate::structure::Adoption>,
    facts: Option<&'a hc_proto::terminal::RepositoryFacts>,
    members: &[String],
    term_by_id: &BTreeMap<&str, &'a Terminal>,
) -> (&'a str, Option<&'a str>) {
    if let Some(chosen) = adopted.filter(|a| a.custom_label && !a.name.is_empty()) {
        return (&chosen.name, None);
    }
    // A space's own name is a chosen one when the app holds it; an hc-tui
    // space's `herdr.space` label is only its identity once an adoption
    // records its name.
    let automatic_adoption = adopted.is_some();
    if space.custom_name && (space.from_app || !automatic_adoption) {
        return (&space.name, None);
    }
    // A space named only by an opaque id has no chosen name to keep.
    let nameless = !space.from_app && crate::structure::is_opaque_id(&space.name);
    if (space.from_app || automatic_adoption || nameless)
        && let Some((terminal, folder)) = live_space_folder(members, term_by_id)
    {
        return (folder, (!space.from_app).then_some(terminal));
    }
    let label = facts
        .and_then(|facts| facts.auto_label.as_deref())
        .or_else(|| {
            adopted
                .map(|a| a.name.as_str())
                .filter(|n| !n.is_empty() && !crate::structure::is_opaque_id(n))
        })
        .unwrap_or(&space.name);
    (label, None)
}

/// The folder name an unnamed Herdr-app space shows, as the app's spaces list
/// does: where its first terminal is working now (the foreground
/// process's folder, else the shell's), so a space follows its agent
/// rather than the folder it was created in. Comes with that terminal.
fn live_space_folder<'a>(
    members: &[String],
    term_by_id: &BTreeMap<&str, &'a Terminal>,
) -> Option<(&'a str, &'a str)> {
    members
        .iter()
        .filter_map(|id| term_by_id.get(id.as_str()).copied())
        .find_map(|term| {
            let cwd = term
                .foreground
                .as_ref()
                .map(|fg| fg.cwd.as_str())
                .filter(|cwd| !cwd.is_empty())
                .unwrap_or(term.cwd.as_str());
            if cwd.is_empty() {
                return None;
            }
            let name = cwd.trim_end_matches('/').rsplit('/').next()?;
            Some((
                term.address.as_str(),
                if name.is_empty() { "/" } else { name },
            ))
        })
}

#[cfg(test)]
pub(super) fn endpoint_snapshot(
    terms: &[&Terminal],
    selected: Option<&str>,
    generation: u64,
    revision: u64,
) -> ClientShellSnapshot {
    let spaces = crate::structure::read(terms, &serde_json::Value::Null, None);
    structured_snapshot_from_spaces(
        &spaces,
        terms,
        selected,
        generation,
        revision,
        &crate::structure::Document::default(),
        None,
    )
    .0
}
