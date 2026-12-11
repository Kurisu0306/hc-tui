//! Writing an import plan (`crate::import_v1`) to the core: one kept,
//! labelled shell per pane, then every space, tab and split in a single
//! layout write. Nothing is replayed — a failure names the terminals that
//! were already created so they can be closed by hand.
use super::rpc::update;
use crate::import_v1::{Plan, PlanTree};
use crate::structure::{Adoption, TabLayout, Tree};
use hc_proto::client::Client;
use hc_proto::terminal::RunParams;
use std::collections::BTreeMap;

/// What an import created.
#[derive(Debug, Default)]
pub struct Imported {
    pub spaces: usize,
    pub tabs: usize,
    pub terminals: Vec<String>,
    pub hibernated: usize,
}

fn random_id() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|e| format!("no random source for ids: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn tree(plan: &PlanTree, addresses: &[String]) -> Tree {
    match plan {
        PlanTree::Pane(index) => Tree::pane(addresses[*index].clone()),
        PlanTree::Split {
            vertical,
            ratio,
            first,
            second,
        } => Tree::split(
            tree(first, addresses),
            tree(second, addresses),
            *vertical,
            *ratio,
        ),
    }
}

struct TabWrite {
    key: String,
    local: String,
    raw: String,
    layout: TabLayout,
}

struct SpaceWrite {
    key: String,
    adoption: Adoption,
    tabs: Vec<TabWrite>,
    active: usize,
}

/// Create the plan's terminals and write its layout. `ids` supplies the
/// opaque space and tab ids (random in production).
pub(crate) async fn import_with(
    client: &Client,
    plan: &Plan,
    mut ids: impl FnMut() -> Result<String, String>,
) -> Result<Imported, String> {
    for method in ["terminal.run", "doc.get", "doc.set"] {
        if let Some(reason) = client.explain_unavailable(method) {
            return Err(reason);
        }
    }
    let mut imported = Imported::default();
    let mut spaces = Vec::new();
    let mut focus = None;
    for (space_index, space) in plan.spaces.iter().enumerate() {
        let space_raw = ids()?;
        let space_local = format!("space:{}:{space_raw}", space_raw.len());
        let space_key = crate::project::layout_key(None, &space_local);
        let mut tabs = Vec::new();
        for tab in &space.tabs {
            let tab_raw = ids()?;
            let tab_local = format!("{space_local}/tab:{}:{tab_raw}", tab_raw.len());
            let mut addresses = Vec::new();
            for pane in &tab.panes {
                let mut labels = BTreeMap::from([
                    ("herdr.space".to_owned(), space_raw.clone()),
                    ("herdr.tab".to_owned(), tab_raw.clone()),
                    ("herdr.seen".to_owned(), "0".to_owned()),
                ]);
                if let Some(label) = &pane.label {
                    labels.insert("herdr.title".into(), label.clone());
                }
                if let Some(note) = pane.agent.as_ref().and_then(|agent| agent.hibernation()) {
                    labels.insert(crate::hibernate::LABEL.into(), note.encode());
                    imported.hibernated += 1;
                }
                let run = client
                    .terminal_run(RunParams {
                        cwd: Some(pane.cwd.clone()),
                        no_parent: true,
                        no_notify: true,
                        keep: true,
                        rm: true,
                        env: BTreeMap::from([("HERDR_ENV".into(), "1".into())]),
                        labels,
                        ..Default::default()
                    })
                    .await
                    .map_err(|error| {
                        format!(
                            "terminal.run in {} failed: {error}; created so far: {}",
                            pane.cwd,
                            imported.terminals.join(" ")
                        )
                    })?;
                addresses.push(run.terminal.address.clone());
                imported.terminals.push(run.terminal.address);
            }
            let focused = tab
                .focused
                .and_then(|index| addresses.get(index))
                .or(addresses.first())
                .cloned();
            let layout = TabLayout {
                root: Some(tree(&tab.root, &addresses)),
                zoomed: focused
                    .clone()
                    .filter(|_| tab.zoomed && addresses.len() > 1),
                focused,
                name: tab.name.clone(),
                ..Default::default()
            };
            tabs.push(TabWrite {
                key: crate::project::layout_key(None, &tab_local),
                local: tab_local,
                raw: tab_raw,
                layout,
            });
        }
        let active = space.active_tab.min(tabs.len().saturating_sub(1));
        if plan.active == Some(space_index) || (plan.active.is_none() && space_index == 0) {
            focus = tabs.get(active).and_then(|tab| tab.layout.focused.clone());
        }
        imported.spaces += 1;
        imported.tabs += tabs.len();
        spaces.push(SpaceWrite {
            adoption: Adoption {
                machine: None,
                space: space_raw,
                tabs: tabs
                    .iter()
                    .map(|tab| (tab.key.clone(), tab.raw.clone()))
                    .collect(),
                name: space.name.clone(),
                custom_label: space.custom_label,
                ..Default::default()
            },
            key: space_key,
            tabs,
            active,
        });
    }
    update(client, |document| {
        for space in &spaces {
            for tab in &space.tabs {
                document.tabs.insert(tab.key.clone(), tab.layout.clone());
            }
            document.order.insert(
                space.key.clone(),
                space.tabs.iter().map(|tab| tab.local.clone()).collect(),
            );
            if let Some(tab) = space.tabs.get(space.active) {
                document.active.insert(space.key.clone(), tab.key.clone());
            }
            document
                .adoptions
                .insert(space.key.clone(), space.adoption.clone());
        }
        // The imported session's focus becomes the shared one only when
        // no client has chosen one.
        if document.focus.is_none() {
            document.focus = focus.clone();
        }
        Ok(())
    })
    .await
    .map_err(|error| {
        format!(
            "{error}; the terminals were created without their layout: {}",
            imported.terminals.join(" ")
        )
    })?;
    Ok(imported)
}

/// `import_with` with random ids.
pub async fn import(client: &Client, plan: &Plan) -> Result<Imported, String> {
    import_with(client, plan, random_id).await
}
