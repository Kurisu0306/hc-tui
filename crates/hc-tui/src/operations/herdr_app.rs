//! Surgical, opt-in registration of newly created workspaces and
//! single-terminal tabs into `herdr-app` (issue #168).

use hc_proto::{
    client::{CallError, Client},
    doc::{DocGetParams, DocSetParams},
};
use serde_json::{Value, json};
use std::time::Duration;

const REGISTER_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_ATTEMPTS: usize = 8;
const MAX_DOC_BYTES: usize = 1024 * 1024;

pub(super) struct Registration {
    pub machine: Option<String>,
    pub local_terminal: String,
    pub raw_space: String,
    pub raw_tab: String,
    pub tab_name: String,
    /// `Some((name, folder))` when creating a brand-new workspace; `None` when
    /// adding a tab inside an existing space.
    pub new_space: Option<(String, String)>,
}

pub(super) async fn register(client: &Client, reg: Registration) -> Result<(), String> {
    tokio::time::timeout(REGISTER_TIMEOUT, register_inner(client, &reg))
        .await
        .map_err(|_| "herdr-app registration timed out".to_owned())?
}

async fn register_inner(client: &Client, reg: &Registration) -> Result<(), String> {
    for _ in 0..MAX_ATTEMPTS {
        let current = client
            .doc_get(DocGetParams {
                name: "herdr-app".into(),
                on: reg.machine.clone(),
            })
            .await
            .map_err(|e| format!("herdr-app read failed: {e}"))?;
        let Some(value) = patch_document(current.value, current.version, reg)? else {
            return Ok(());
        };
        if serde_json::to_vec(&value).map_err(|e| e.to_string())?.len() > MAX_DOC_BYTES {
            return Err("herdr-app document exceeds the core's size limit".into());
        }
        match client
            .doc_set(DocSetParams {
                name: "herdr-app".into(),
                on: reg.machine.clone(),
                value,
                version: current.version,
            })
            .await
        {
            Ok(_) => return Ok(()),
            Err(CallError::Rpc(error))
                if error.is_kind(hc_proto::jsonrpc::error_kind::CONFLICT) =>
            {
                continue;
            }
            Err(error) => return Err(format!("herdr-app write failed: {error}")),
        }
    }
    Err("herdr-app kept changing; registration skipped".into())
}

/// Returns `Ok(Some(patched))` when a write is needed, `Ok(None)` when the
/// terminal or tab is already registered, and `Err` on malformed structure or
/// unmet preconditions.
pub(super) fn patch_document(
    mut value: Value,
    version: u64,
    reg: &Registration,
) -> Result<Option<Value>, String> {
    if reg.local_terminal.is_empty() || reg.raw_space.is_empty() || reg.raw_tab.is_empty() {
        return Err("Invalid herdr-app registration identity".into());
    }
    if value.is_null() {
        if version != 0 {
            return Err("herdr-app document was deleted; refusing to resurrect".into());
        }
        value = json!({ "spaces": [] });
    }
    let root = value
        .as_object_mut()
        .ok_or("herdr-app document is not a JSON object")?;
    if !root.contains_key("spaces") {
        if version != 0 {
            return Err("herdr-app document is missing spaces".into());
        }
        root.insert("spaces".into(), json!([]));
    }
    let spaces = root
        .get_mut("spaces")
        .and_then(Value::as_array_mut)
        .ok_or("herdr-app spaces is not an array")?;

    if contains_terminal(spaces, &reg.local_terminal) {
        return Ok(None);
    }

    let tab = new_tab_value(&reg.raw_tab, &reg.tab_name, &reg.local_terminal);
    if let Some(space) = spaces
        .iter_mut()
        .find(|s| s.get("id").and_then(Value::as_str) == Some(&reg.raw_space))
    {
        let space_obj = space
            .as_object_mut()
            .ok_or("herdr-app space entry is not an object")?;
        let tabs = space_obj
            .get_mut("tabs")
            .and_then(Value::as_array_mut)
            .ok_or("herdr-app space tabs is not an array")?;
        if tabs
            .iter()
            .any(|t| t.get("id").and_then(Value::as_str) == Some(&reg.raw_tab))
        {
            return Ok(None);
        }
        tabs.push(tab);
        return Ok(Some(value));
    }

    let Some((name, folder)) = &reg.new_space else {
        return Err("Target space is not in herdr-app".into());
    };
    spaces.push(json!({
        "id": reg.raw_space,
        "name": name,
        "folder": folder,
        "tabs": [tab],
    }));
    Ok(Some(value))
}

fn new_tab_value(tab_id: &str, tab_name: &str, terminal: &str) -> Value {
    json!({
        "id": tab_id,
        "name": tab_name,
        "root": {
            "type": "row",
            "children": [
                {
                    "type": "block",
                    "content": { "terminal": terminal },
                    "size": { "weight": 1.0 }
                }
            ]
        }
    })
}

fn contains_terminal(spaces: &[Value], terminal: &str) -> bool {
    spaces.iter().any(|space| {
        space
            .get("tabs")
            .and_then(Value::as_array)
            .is_some_and(|tabs| {
                tabs.iter().any(|tab| {
                    tab.get("root")
                        .is_some_and(|root| node_has_terminal(root, terminal))
                })
            })
    })
}

fn node_has_terminal(node: &Value, terminal: &str) -> bool {
    if node
        .get("content")
        .and_then(|c| c.get("terminal"))
        .and_then(Value::as_str)
        == Some(terminal)
    {
        return true;
    }
    for key in ["children", "floating"] {
        if let Some(items) = node.get(key).and_then(Value::as_array)
            && items.iter().any(|child| node_has_terminal(child, terminal))
        {
            return true;
        }
    }
    false
}
