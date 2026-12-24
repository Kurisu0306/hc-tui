//! Fallback readers (`machine.exec` and local `tokio::fs`) and byte/line
//! decoding for the file preview worker.

use std::io::Read;
use std::time::Duration;

use hc_proto::client::Client;
use serde_json::json;

use super::file_preview_worker::{
    LoadedPreview, MAX_PREVIEW_BYTES, PREVIEW_LINE_LIMIT, PreviewContent, ReadError, ReadRequest,
    RpcOutcome, is_method_unavailable, window_offset,
};
use crate::selection::base64_decode;

/// POSIX `sh -c` fallback when a core offers `machine.exec` without `file.read`.
/// Positional parameters: `$1` = raw path, `$2` = cwd (may be empty), `$3` = max bytes.
pub(super) const EXEC_READ_SCRIPT: &str = r#"p="$1"; cwd="$2"; cap="$3"
case "$p" in
  "~") [ -n "$HOME" ] && p="$HOME" ;;
  "~/"*) [ -n "$HOME" ] && p="${HOME%/}${p#?}" ;;
  '$HOME') [ -n "$HOME" ] && p="$HOME" ;;
  '$HOME/'*) [ -n "$HOME" ] && p="${HOME%/}/${p#\$HOME/}" ;;
  '$PWD') [ -n "$cwd" ] && p="$cwd" ;;
  '$PWD/'*) [ -n "$cwd" ] && p="${cwd%/}/${p#\$PWD/}" ;;
esac
case "$p" in
  /*|'~'|'~/'*|'$HOME'|'$HOME/'*) ;;
  *) [ -n "$cwd" ] && p="${cwd%/}/$p" ;;
esac
if [ ! -e "$p" ]; then printf 'ERR\tnot_found\t%s\n' "$p"; exit 0; fi
if [ -d "$p" ]; then printf 'ERR\tis_dir\t%s\n' "$p"; exit 0; fi
if [ ! -f "$p" ]; then printf 'ERR\tnot_regular\t%s\n' "$p"; exit 0; fi
if [ ! -r "$p" ]; then printf 'ERR\tpermission\t%s\n' "$p"; exit 0; fi
size=$(wc -c < "$p" 2>/dev/null | tr -d '[:space:]')
[ -z "$size" ] && size=0
blocks=$(( (cap + 4095) / 4096 ))
printf 'OK\t%s\t%s\n' "$size" "$p"
dd bs=4096 count="$blocks" < "$p" 2>/dev/null"#;

pub(super) async fn try_rpc_machine_exec(
    conn: &Client,
    req: &ReadRequest,
    resolved: &str,
    home: &Option<String>,
    timeout: Duration,
) -> RpcOutcome {
    if conn.explain_unavailable("machine.exec").is_some() {
        return RpcOutcome::Fallback;
    }
    let argv = vec![
        "sh".to_owned(),
        "-c".to_owned(),
        EXEC_READ_SCRIPT.to_owned(),
        "sh".to_owned(),
        req.raw_path.clone(),
        req.cwd.clone().unwrap_or_default(),
        MAX_PREVIEW_BYTES.to_string(),
    ];
    let params = json!({
        "argv": argv,
        "on": req.machine,
        "timeout": timeout.as_secs_f64(),
    });
    let result = match conn
        .call_timeout("machine.exec", Some(params), timeout)
        .await
    {
        Ok(value) => value,
        Err(err) if is_method_unavailable(&err) => return RpcOutcome::Fallback,
        Err(err) => {
            return RpcOutcome::Done(Err(ReadError {
                resolved_path: resolved.to_owned(),
                home: home.clone(),
                message: err.to_string(),
            }));
        }
    };
    if result["timed_out"].as_bool().unwrap_or(false) {
        return RpcOutcome::Done(Err(ReadError {
            resolved_path: resolved.to_owned(),
            home: home.clone(),
            message: "Timed out reading file".into(),
        }));
    }
    let Some(bytes) = result["stdout"].as_str().and_then(base64_decode) else {
        return RpcOutcome::Done(Err(ReadError {
            resolved_path: resolved.to_owned(),
            home: home.clone(),
            message: "Failed to decode file preview output".into(),
        }));
    };
    let exec_truncated = result["truncated"].as_bool().unwrap_or(false);
    RpcOutcome::Done(parse_exec_payload(
        &bytes,
        resolved,
        home.clone(),
        req.target_line,
        exec_truncated,
    ))
}

fn parse_exec_payload(
    bytes: &[u8],
    fallback_path: &str,
    home: Option<String>,
    target_line: Option<u32>,
    exec_truncated: bool,
) -> Result<LoadedPreview, ReadError> {
    let Some(nl) = bytes.iter().position(|&b| b == b'\n') else {
        return Err(ReadError {
            resolved_path: fallback_path.to_owned(),
            home,
            message: "Unexpected response while reading file".into(),
        });
    };
    let header = String::from_utf8_lossy(&bytes[..nl]);
    let parts: Vec<&str> = header.splitn(3, '\t').collect();
    if parts.first() == Some(&"ERR") {
        let path = parts
            .get(2)
            .filter(|s| !s.is_empty())
            .copied()
            .unwrap_or(fallback_path);
        let msg = match parts.get(1).copied().unwrap_or("") {
            "not_found" => "File not found",
            "is_dir" => "Directories cannot be previewed",
            "not_regular" => "Special files cannot be previewed",
            "permission" => "Permission denied",
            _ => "Unable to read file",
        };
        return Err(ReadError {
            resolved_path: path.to_owned(),
            home,
            message: msg.into(),
        });
    }
    if parts.first() != Some(&"OK") {
        return Err(ReadError {
            resolved_path: fallback_path.to_owned(),
            home,
            message: "Unable to read file".into(),
        });
    }
    let total_bytes = parts
        .get(1)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let path = parts
        .get(2)
        .filter(|s| !s.is_empty())
        .copied()
        .unwrap_or(fallback_path);
    let body = &bytes[nl + 1..];
    decode_raw_bytes(
        path.to_owned(),
        home,
        body,
        total_bytes > body.len() || exec_truncated,
        target_line,
    )
}

pub(super) async fn read_local_file(
    resolved: &str,
    home: Option<String>,
    target_line: Option<u32>,
) -> Result<LoadedPreview, ReadError> {
    let path = resolved.to_owned();
    let home_clone = home.clone();
    tokio::task::spawn_blocking(move || read_local_file_sync(&path, home_clone, target_line))
        .await
        .unwrap_or_else(|err| {
            Err(ReadError {
                resolved_path: resolved.to_owned(),
                home,
                message: err.to_string(),
            })
        })
}

fn read_local_file_sync(
    resolved: &str,
    home: Option<String>,
    target_line: Option<u32>,
) -> Result<LoadedPreview, ReadError> {
    let meta = std::fs::metadata(resolved).map_err(|err| ReadError {
        resolved_path: resolved.to_owned(),
        home: home.clone(),
        message: match err.kind() {
            std::io::ErrorKind::NotFound => "File not found".into(),
            std::io::ErrorKind::PermissionDenied => "Permission denied".into(),
            _ => err.to_string(),
        },
    })?;
    if meta.is_dir() {
        return Err(ReadError {
            resolved_path: resolved.to_owned(),
            home,
            message: "Directories cannot be previewed".into(),
        });
    }
    if !meta.is_file() {
        return Err(ReadError {
            resolved_path: resolved.to_owned(),
            home,
            message: "Special files cannot be previewed".into(),
        });
    }
    let file = std::fs::File::open(resolved).map_err(|err| ReadError {
        resolved_path: resolved.to_owned(),
        home: home.clone(),
        message: err.to_string(),
    })?;
    let mut buf = Vec::with_capacity((meta.len() as usize).min(MAX_PREVIEW_BYTES + 1));
    file.take((MAX_PREVIEW_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|err| ReadError {
            resolved_path: resolved.to_owned(),
            home: home.clone(),
            message: err.to_string(),
        })?;
    let truncated = buf.len() > MAX_PREVIEW_BYTES;
    if truncated {
        buf.truncate(MAX_PREVIEW_BYTES);
    }
    decode_raw_bytes(resolved.to_owned(), home, &buf, truncated, target_line)
}

pub(super) fn decode_raw_bytes(
    resolved_path: String,
    home: Option<String>,
    bytes: &[u8],
    byte_truncated: bool,
    target_line: Option<u32>,
) -> Result<LoadedPreview, ReadError> {
    if bytes.contains(&0) {
        return Err(ReadError {
            resolved_path,
            home,
            message: "Binary or non-UTF-8 file cannot be previewed".into(),
        });
    }
    let valid_text = match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(err) if byte_truncated && err.error_len().is_none() => {
            std::str::from_utf8(&bytes[..err.valid_up_to()]).map_err(|_| ReadError {
                resolved_path: resolved_path.clone(),
                home: home.clone(),
                message: "Binary or non-UTF-8 file cannot be previewed".into(),
            })?
        }
        Err(_) => {
            return Err(ReadError {
                resolved_path,
                home,
                message: "Binary or non-UTF-8 file cannot be previewed".into(),
            });
        }
    };
    let all_lines = split_preview_lines(valid_text);
    let total_lines = all_lines.len();
    let mut start_idx = window_offset(target_line).saturating_sub(1);
    if start_idx >= total_lines && total_lines > 0 {
        start_idx = total_lines.saturating_sub(PREVIEW_LINE_LIMIT);
    }
    let end_idx = (start_idx + PREVIEW_LINE_LIMIT).min(total_lines);
    let windowed = start_idx > 0 || end_idx < total_lines;
    Ok(LoadedPreview {
        resolved_path,
        home,
        content: PreviewContent::Text {
            first_line: start_idx + 1,
            total_lines,
            lines: all_lines[start_idx..end_idx].to_vec(),
            truncated: byte_truncated || windowed,
        },
    })
}

pub(super) fn build_loaded_preview(
    resolved_path: String,
    home: Option<String>,
    text: &str,
    first_line: usize,
    total_lines: usize,
    extra_truncated: bool,
) -> LoadedPreview {
    let (capped, byte_truncated) = if text.len() > MAX_PREVIEW_BYTES {
        let mut cut = MAX_PREVIEW_BYTES;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        (&text[..cut], true)
    } else {
        (text, false)
    };
    let lines = split_preview_lines(capped);
    let total = total_lines.max(first_line.saturating_sub(1) + lines.len());
    let windowed = first_line > 1 || first_line.saturating_sub(1) + lines.len() < total;
    LoadedPreview {
        resolved_path,
        home,
        content: PreviewContent::Text {
            first_line: first_line.max(1),
            total_lines: total,
            lines,
            truncated: extra_truncated || byte_truncated || windowed,
        },
    }
}

pub(super) fn split_preview_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    body.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
        .collect()
}
