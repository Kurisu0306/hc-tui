//! The workspace branch probe's wire calls: `machine.exec` of the
//! read-only `git rev-parse` (and, for a branch, `git rev-list` for the
//! ahead/behind counts), on the terminal's machine (`on` unset for
//! the connected core's own). The result is classified, never kept: an
//! answer, a refusal that turns this machine's probe off, or a failure
//! that may pass. Only a refusal that holds for the whole connection
//! turns a machine off; a machine that is unknown, down or failed to
//! start git for the moment is asked again on the next trigger. Nothing
//! from it is logged or shown.

use super::waiting_wire::{OP, base64_decode};
use crate::workspace_branch::{self, Answer};
use hc_proto::client::{CallError, Client};
use hc_proto::jsonrpc::error_kind;
use serde_json::json;

/// How one exec ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ran {
    /// Git ran and answered (a branch, detached, not a repo, failed).
    Answered(Answer),
    /// The core does not offer exec, denies it to this client, or
    /// rejects the probe's fixed params: stop asking this machine for the
    /// connection's life.
    Refused,
    /// Anything else (a timeout, a dropped connection, a machine that is
    /// unknown, down or needs an update now, git that failed to start):
    /// blank, asked again on the next trigger.
    Failed,
}

/// The error kinds that hold for the whole connection, whatever is asked
/// next. herdr-core's `machine.exec` also returns `machine_unknown`,
/// `unavailable`, `needs_update` and `spawn_failed`; each describes the
/// machine now and can pass while hc-tui stays connected (`hc machine
/// update` clears `needs_update`, for one), so they leave the machine on.
const REFUSALS: [&str; 3] = [
    error_kind::DENIED,
    error_kind::UNKNOWN_METHOD,
    error_kind::INVALID_PARAMS,
];

/// The text of a base64 `ExecResult` stream, lossy: only line shape and
/// git's "not a git repository" are read from it.
fn text(value: &serde_json::Value) -> String {
    value
        .as_str()
        .and_then(base64_decode)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// Runs the read-only `rev-list` for a branch's ahead/behind counts.
/// Any failure (no upstream, an error, a timeout) is `None`: it never
/// touches the branch the first command found.
async fn ahead_behind(
    conn: &Client,
    machine: &Option<String>,
    cwd: &str,
) -> Option<(usize, usize)> {
    let params = json!({
        "argv": workspace_branch::ahead_behind_argv(cwd),
        "on": machine,
        "timeout": OP.as_secs_f64(),
    });
    let result = conn
        .call_timeout("machine.exec", Some(params), OP)
        .await
        .ok()?;
    workspace_branch::parse_ahead_behind(
        result["code"].as_i64().unwrap_or(-1),
        result["timed_out"].as_bool().unwrap_or(false),
        &text(&result["stdout"]),
    )
}

/// Runs the probe for `cwd` on `machine` and classifies the outcome: the
/// `rev-parse`, then, for a branch, the ahead/behind `rev-list`.
pub(super) async fn rev_parse(conn: &Client, machine: &Option<String>, cwd: &str) -> Ran {
    let params = json!({
        "argv": workspace_branch::argv(cwd),
        "on": machine,
        "timeout": OP.as_secs_f64(),
    });
    match conn.call_timeout("machine.exec", Some(params), OP).await {
        Ok(result) => {
            let mut answer = workspace_branch::parse(
                result["code"].as_i64().unwrap_or(-1),
                result["timed_out"].as_bool().unwrap_or(false),
                &text(&result["stdout"]),
                &text(&result["stderr"]),
            );
            if answer.branch.is_some() {
                answer.ahead_behind = ahead_behind(conn, machine, cwd).await;
            }
            Ran::Answered(answer)
        }
        Err(CallError::Unsupported { .. }) => Ran::Refused,
        Err(CallError::Rpc(error)) if REFUSALS.iter().any(|kind| error.is_kind(kind)) => {
            Ran::Refused
        }
        Err(_) => Ran::Failed,
    }
}
