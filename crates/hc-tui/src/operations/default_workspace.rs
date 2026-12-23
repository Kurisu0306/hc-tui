//! One default workspace however many clients watch the core empty. The core
//! has no conditional create, so the clients agree first: whoever writes the
//! claim into the shared layout document (CAS) creates, the others stand by.
use super::{BTreeMap, Document};
use crate::app::popup::POPUP_LABEL;
use hc_proto::{client::Client, terminal::ListParams};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

const KEY: &str = "default_workspace";
const HELD: &str = "Another client is creating the default workspace";
/// A claim outlives its creation only when that client died, lost its
/// connection or ran out of time: no creation runs longer than the action
/// deadline.
const CLAIM_MS: u64 = 20_000;

#[derive(Serialize, Deserialize)]
struct Claim {
    space: String,
    at_ms: u64,
}

/// Whether this client may create the default workspace now. `known` are the
/// terminals it saw when it found no workspace; any other one means somebody
/// filled the core meanwhile.
pub(super) async fn claim(
    client: &Client,
    space: &str,
    known: &BTreeMap<String, u64>,
) -> Result<bool, String> {
    let at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let claimed = super::rpc::update(client, |document| {
        let held = document
            .extra
            .get(KEY)
            .and_then(|value| Claim::deserialize(value).ok())
            .is_some_and(|other| at_ms.abs_diff(other.at_ms) < CLAIM_MS);
        if held {
            return Err(HELD.into());
        }
        let claim = Claim {
            space: space.to_owned(),
            at_ms,
        };
        let value = serde_json::to_value(claim).map_err(|e| e.to_string())?;
        document.extra.insert(KEY.into(), value);
        Ok(())
    })
    .await;
    match claimed {
        Ok(_) => {}
        Err(error) if error == HELD => return Ok(false),
        Err(error) => return Err(error),
    }
    // Read after the claim: a creator that finished before it is listed here.
    let listed = match client.terminal_list(ListParams::default()).await {
        Ok(listed) => listed,
        Err(error) => {
            abandon(client, space).await;
            return Err(error.to_string());
        }
    };
    let filled = listed.terminals.iter().any(|t| {
        known.get(&t.address) != Some(&t.created_ms) && !t.labels.contains_key(POPUP_LABEL)
    });
    if filled {
        super::rpc::update(client, |document| {
            release(document, space);
            Ok(())
        })
        .await?;
    }
    Ok(!filled)
}

/// Drop the claim of a creation that failed, so another client need not wait
/// for it to expire. Best effort: the creation's own error is the one to show.
/// After a timeout or a lost connection the terminal may still appear; neither
/// gets here with a working client, so the claim stays.
pub(super) async fn abandon(client: &Client, space: &str) {
    let _ = super::rpc::update(client, |document| {
        release(document, space);
        Ok(())
    })
    .await;
}

/// Drop `space`'s own claim, never another client's.
pub(super) fn release(document: &mut Document, space: &str) {
    if document
        .extra
        .get(KEY)
        .is_some_and(|claim| claim["space"] == space)
    {
        document.extra.remove(KEY);
    }
}
