//! Async cross-machine file reader for the Quick Preview modal.
//!
//! Reads text files without blocking the UI event loop:
//! 1. Native `file.read` RPC on the clicked pane's machine (`on: None` for the
//!    connected core's own machine, `on: Some(machine)` for a remote endpoint).
//! 2. Bounded `machine.exec` fallback when the core does not offer `file.read`.
//! 3. Bounded local `tokio::fs` fallback strictly when targeting a local core's
//!    own machine (`!remote_core && machine.is_none()`) and RPC is unavailable.

use std::collections::BTreeMap;
use std::time::Duration;

use hc_proto::client::{CallError, Client};
use hc_proto::jsonrpc::error_kind;
use hc_proto::watch::OpenRpc;
use serde_json::json;
use tokio::sync::mpsc;

use super::file_preview_audio::{LoadedAudio, load_audio};
use super::file_preview_fallback::{build_loaded_preview, read_local_file, try_rpc_machine_exec};
use super::file_preview_html::LoadedHtml;
use super::file_preview_html_load::load_html;
use super::file_preview_image::{LoadedImage, load_image};
use crate::file_links::{is_audio_path, is_html_path, is_image_path, resolve_path};
use crate::selection::base64_decode;

/// Maximum number of lines requested per preview window.
pub(super) const PREVIEW_LINE_LIMIT: usize = 4000;
/// Maximum byte payload retained in memory for one preview modal.
pub(super) const MAX_PREVIEW_BYTES: usize = 512 * 1024;
/// Per-RPC timeout for file preview reads.
const READ_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Debug, Clone)]
pub(super) struct ReadRequest {
    pub seq: u64,
    pub machine: Option<String>,
    pub raw_path: String,
    pub cwd: Option<String>,
    pub local_home: Option<String>,
    pub local_fallback: bool,
    pub target_line: Option<u32>,
}

#[derive(Debug, Clone)]
pub(super) enum PreviewContent {
    Text {
        first_line: usize,
        total_lines: usize,
        lines: Vec<String>,
        truncated: bool,
    },
    Image(LoadedImage),
    Audio(LoadedAudio),
    Html(Box<LoadedHtml>),
}

#[derive(Debug, Clone)]
pub(super) struct LoadedPreview {
    pub resolved_path: String,
    pub home: Option<String>,
    pub content: PreviewContent,
}

#[derive(Debug, Clone)]
pub(super) struct ReadError {
    pub resolved_path: String,
    pub home: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub(super) struct ReadResponse {
    pub seq: u64,
    pub result: Result<LoadedPreview, ReadError>,
}

pub(super) enum RpcOutcome {
    Done(Result<LoadedPreview, ReadError>),
    Fallback,
}

pub(super) fn spawn_worker(
    open: Option<OpenRpc>,
    mut requests: mpsc::Receiver<ReadRequest>,
    results: mpsc::Sender<ReadResponse>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut client: Option<Client> = None;
        let mut homes: BTreeMap<Option<String>, Option<String>> = BTreeMap::new();
        while let Some(mut req) = requests.recv().await {
            while let Ok(newer) = requests.try_recv() {
                req = newer;
            }
            let seq = req.seq;
            let result = execute_read(&open, &mut client, &mut homes, &req).await;
            if results.send(ReadResponse { seq, result }).await.is_err() {
                return;
            }
        }
    })
}

async fn execute_read(
    open: &Option<OpenRpc>,
    client: &mut Option<Client>,
    homes: &mut BTreeMap<Option<String>, Option<String>>,
    req: &ReadRequest,
) -> Result<LoadedPreview, ReadError> {
    let image_mode = is_image_path(&req.raw_path);
    let audio_mode = !image_mode && is_audio_path(&req.raw_path);
    let html_mode = !image_mode && !audio_mode && is_html_path(&req.raw_path);
    if let Some(opener) = open {
        if client.as_ref().is_none_or(Client::is_closed) {
            homes.clear();
            *client = opener().await.ok();
        }
        if let Some(conn) = client.as_ref() {
            let home = if path_needs_home(&req.raw_path) {
                resolve_machine_home(conn, &req.machine, req.local_home.as_deref(), homes).await
            } else if req.machine.is_none() && req.local_home.is_some() {
                req.local_home.clone()
            } else {
                homes.get(&req.machine).cloned().flatten()
            };
            let resolved = resolve_path(&req.raw_path, req.cwd.as_deref(), home.as_deref());
            if image_mode {
                return load_image(Some(conn), req, resolved, home).await;
            }
            if audio_mode {
                return load_audio(Some(conn), req, resolved, home).await;
            }
            if html_mode {
                return load_html(Some(conn), req, resolved, home).await;
            }
            match try_rpc_file_read(conn, req, &resolved, &home).await {
                RpcOutcome::Done(res) => return res,
                RpcOutcome::Fallback => {}
            }
            match try_rpc_machine_exec(conn, req, &resolved, &home, READ_TIMEOUT).await {
                RpcOutcome::Done(res) => return res,
                RpcOutcome::Fallback => {}
            }
            if !req.local_fallback {
                return Err(ReadError {
                    resolved_path: resolved,
                    home,
                    message: "Core does not offer file.read or machine.exec".into(),
                });
            }
        } else if !req.local_fallback {
            let resolved =
                resolve_path(&req.raw_path, req.cwd.as_deref(), req.local_home.as_deref());
            return Err(ReadError {
                resolved_path: resolved,
                home: req.local_home.clone(),
                message: "Cannot reach core to read file".into(),
            });
        }
    }
    let home = req.local_home.clone();
    let resolved = resolve_path(&req.raw_path, req.cwd.as_deref(), home.as_deref());
    if image_mode {
        return load_image(None, req, resolved, home).await;
    }
    if audio_mode {
        return load_audio(None, req, resolved, home).await;
    }
    if html_mode {
        return load_html(None, req, resolved, home).await;
    }
    if !req.local_fallback {
        return Err(ReadError {
            resolved_path: resolved,
            home,
            message: "Remote file preview requires a live core connection".into(),
        });
    }
    read_local_file(&resolved, home, req.target_line).await
}

fn path_needs_home(raw: &str) -> bool {
    raw == "~" || raw.starts_with("~/") || raw == "$HOME" || raw.starts_with("$HOME/")
}

async fn resolve_machine_home(
    conn: &Client,
    machine: &Option<String>,
    local_home: Option<&str>,
    homes: &mut BTreeMap<Option<String>, Option<String>>,
) -> Option<String> {
    if machine.is_none()
        && let Some(home) = local_home.filter(|h| !h.is_empty())
    {
        return Some(home.to_owned());
    }
    if let Some(cached) = homes.get(machine) {
        return cached.clone();
    }
    if conn.explain_unavailable("machine.exec").is_some() {
        return None;
    }
    let probes: &[&[&str]] = &[
        &["sh", "-c", "printf %s \"$HOME\""],
        &[
            "powershell.exe",
            "-NoProfile",
            "-Command",
            "[Console]::Write($HOME)",
        ],
    ];
    let mut found = None;
    for probe in probes {
        let params = json!({
            "argv": probe,
            "on": machine,
            "timeout": READ_TIMEOUT.as_secs_f64(),
        });
        if let Ok(result) = conn
            .call_timeout("machine.exec", Some(params), READ_TIMEOUT)
            .await
            && result["code"].as_i64() == Some(0)
            && let Some(bytes) = result["stdout"].as_str().and_then(base64_decode)
            && let Ok(text) = String::from_utf8(bytes)
        {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                found = Some(trimmed.to_owned());
                break;
            }
        }
    }
    homes.insert(machine.clone(), found.clone());
    found
}

pub(super) fn window_offset(target_line: Option<u32>) -> usize {
    let Some(line) = target_line.map(|n| n as usize) else {
        return 1;
    };
    if line <= PREVIEW_LINE_LIMIT / 2 {
        1
    } else {
        line.saturating_sub(PREVIEW_LINE_LIMIT / 3).max(1)
    }
}

async fn try_rpc_file_read(
    conn: &Client,
    req: &ReadRequest,
    resolved: &str,
    home: &Option<String>,
) -> RpcOutcome {
    if conn.explain_unavailable("file.read").is_some() {
        return RpcOutcome::Fallback;
    }
    let offset = window_offset(req.target_line);
    let reply = match call_file_read(conn, &req.machine, resolved, req.cwd.as_deref(), offset).await
    {
        Ok(value) => value,
        Err(err) if is_method_unavailable(&err) => return RpcOutcome::Fallback,
        Err(err) => {
            return RpcOutcome::Done(Err(ReadError {
                resolved_path: resolved.to_owned(),
                home: home.clone(),
                message: format_file_read_error(err),
            }));
        }
    };
    let mut text = reply["text"].as_str().unwrap_or_default().to_owned();
    let mut first = reply["first"].as_u64().unwrap_or(offset as u64).max(1) as usize;
    let total_lines = reply["lines"].as_u64().unwrap_or(0) as usize;
    if offset > 1 && text.is_empty() && total_lines > 0 {
        let tail_offset = total_lines
            .saturating_sub(PREVIEW_LINE_LIMIT.saturating_sub(1))
            .max(1);
        if let Ok(tail) = call_file_read(
            conn,
            &req.machine,
            resolved,
            req.cwd.as_deref(),
            tail_offset,
        )
        .await
        {
            text = tail["text"].as_str().unwrap_or_default().to_owned();
            first = tail["first"].as_u64().unwrap_or(tail_offset as u64).max(1) as usize;
        }
    }
    RpcOutcome::Done(Ok(build_loaded_preview(
        resolved.to_owned(),
        home.clone(),
        &text,
        first,
        total_lines,
        false,
    )))
}

async fn call_file_read(
    conn: &Client,
    machine: &Option<String>,
    path: &str,
    cwd: Option<&str>,
    offset: usize,
) -> Result<serde_json::Value, CallError> {
    let mut params = serde_json::Map::new();
    params.insert("path".into(), json!(path));
    params.insert("offset".into(), json!(offset));
    params.insert("limit".into(), json!(PREVIEW_LINE_LIMIT));
    if let Some(on) = machine {
        params.insert("on".into(), json!(on));
    }
    if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
        params.insert("cwd".into(), json!(cwd));
    }
    conn.call_timeout(
        "file.read",
        Some(serde_json::Value::Object(params)),
        READ_TIMEOUT,
    )
    .await
}

pub(super) fn is_method_unavailable(err: &CallError) -> bool {
    match err {
        CallError::Unsupported { .. } => true,
        CallError::Rpc(rpc) => {
            rpc.is_kind(error_kind::UNKNOWN_METHOD) || rpc.is_kind(error_kind::DENIED)
        }
        _ => false,
    }
}

fn format_file_read_error(err: CallError) -> String {
    match err {
        CallError::Rpc(rpc) if rpc.is_kind(error_kind::NOT_FOUND) => "File not found".into(),
        CallError::Rpc(rpc) if rpc.is_kind("not_text") => {
            "Binary or non-UTF-8 file cannot be previewed".into()
        }
        CallError::Timeout => "Timed out reading file".into(),
        other => other.to_string(),
    }
}
