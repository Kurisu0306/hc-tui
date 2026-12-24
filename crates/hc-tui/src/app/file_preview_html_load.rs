//! Cross-machine HTML loading for Quick Preview (bounded local direct read and
//! chunked remote `machine.exec` transfer).

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hc_proto::client::Client;
use serde_json::json;

use super::file_preview_fallback::build_loaded_preview;
use super::file_preview_html::{HtmlFigure, LoadedHtml};
use super::file_preview_html_parse::{ParsedImageSource, parse_html};
use super::file_preview_html_tokens::sanitize_html_source_for_display;
use super::file_preview_image::{decode_image_bytes, format_byte_size};
use super::file_preview_worker::{
    LoadedPreview, MAX_PREVIEW_BYTES, PreviewContent, ReadError, ReadRequest, is_method_unavailable,
};
use crate::selection::base64_decode;

/// Maximum local HTML payload read directly from disk.
pub(super) const MAX_LOCAL_HTML_BYTES: usize = 64 * 1024 * 1024;
/// Maximum remote HTML payload transferred in chunks over `machine.exec`.
pub(super) const MAX_REMOTE_HTML_BYTES: usize = 48 * 1024 * 1024;
/// Maximum size of a single relative local image referenced by an HTML file.
const MAX_LOCAL_REL_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// Total byte budget for all local relative images loaded for one HTML report.
const MAX_LOCAL_REL_IMAGES_TOTAL: usize = 24 * 1024 * 1024;
/// Block size (`64 KiB`) and blocks per chunk (`6 MiB`, under `machine.exec`'s 8 MiB cap).
const REMOTE_BLOCK_BYTES: usize = 65_536;
const REMOTE_CHUNK_BLOCKS: usize = 96;
/// Per-chunk timeout for remote HTML transfer over `machine.exec`.
const HTML_TIMEOUT: Duration = Duration::from_secs(15);

/// POSIX `sh -c` chunked reader for remote HTML files (`$1` path, `$2` cwd,
/// `$3` max bytes, `$4` skip blocks of 64 KiB, `$5` block count).
pub(super) const EXEC_HTML_CHUNK_SCRIPT: &str = r#"p="$1"; cwd="$2"; cap="$3"; skip="$4"; count="$5"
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
if [ "$size" -gt "$cap" ]; then printf 'ERR\ttoo_large\t%s\t%s\n' "$p" "$size"; exit 0; fi
printf 'OK\t%s\t%s\n' "$size" "$p"
if [ "$skip" -eq 0 ] && [ "$size" -le $((count * 65536)) ]; then
  cat < "$p" 2>/dev/null
else
  dd if="$p" bs=65536 skip="$skip" count="$count" 2>/dev/null
fi"#;

fn read_err(resolved: &str, home: &Option<String>, message: impl Into<String>) -> ReadError {
    ReadError {
        resolved_path: resolved.to_owned(),
        home: home.clone(),
        message: message.into(),
    }
}

/// Loads an HTML file directly from the local filesystem when targeting the
/// local core's own machine, otherwise fetches it in chunks via `machine.exec`.
pub(super) async fn load_html(
    conn: Option<&Client>,
    req: &ReadRequest,
    resolved: String,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    if req.local_fallback {
        return load_local_html(resolved, home).await;
    }
    let Some(conn) = conn else {
        return Err(read_err(
            &resolved,
            &home,
            "Remote HTML preview requires a live core connection",
        ));
    };
    load_remote_html(conn, req, resolved, home).await
}

async fn load_local_html(
    resolved: String,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    let path = resolved.clone();
    let home_clone = home.clone();
    tokio::task::spawn_blocking(move || load_local_html_sync(&path, home_clone))
        .await
        .unwrap_or_else(|err| Err(read_err(&resolved, &home, err.to_string())))
}

fn load_local_html_sync(resolved: &str, home: Option<String>) -> Result<LoadedPreview, ReadError> {
    let meta = std::fs::metadata(resolved).map_err(|err| {
        let msg = match err.kind() {
            std::io::ErrorKind::NotFound => "File not found".into(),
            std::io::ErrorKind::PermissionDenied => "Permission denied".into(),
            _ => err.to_string(),
        };
        read_err(resolved, &home, msg)
    })?;
    if meta.is_dir() {
        return Err(read_err(resolved, &home, "Directories cannot be previewed"));
    }
    if !meta.is_file() {
        return Err(read_err(
            resolved,
            &home,
            "Special files cannot be previewed",
        ));
    }
    let file_size = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    if file_size > MAX_LOCAL_HTML_BYTES {
        return Err(read_err(
            resolved,
            &home,
            format!(
                "HTML file is too large to preview ({}, limit {})",
                format_byte_size(file_size),
                format_byte_size(MAX_LOCAL_HTML_BYTES)
            ),
        ));
    }
    let file =
        std::fs::File::open(resolved).map_err(|err| read_err(resolved, &home, err.to_string()))?;
    let mut bytes = Vec::with_capacity(file_size.min(MAX_LOCAL_HTML_BYTES + 1));
    file.take((MAX_LOCAL_HTML_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|err| read_err(resolved, &home, err.to_string()))?;
    if bytes.len() > MAX_LOCAL_HTML_BYTES {
        return Err(read_err(
            resolved,
            &home,
            format!(
                "HTML file exceeds {} preview limit",
                format_byte_size(MAX_LOCAL_HTML_BYTES)
            ),
        ));
    }
    let base_dir = Path::new(resolved).parent();
    let loaded = build_loaded_html(resolved, bytes, base_dir);
    Ok(LoadedPreview {
        resolved_path: resolved.to_owned(),
        home,
        content: PreviewContent::Html(Box::new(loaded)),
    })
}

async fn load_remote_html(
    conn: &Client,
    req: &ReadRequest,
    resolved: String,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    if conn.explain_unavailable("machine.exec").is_some() {
        return Err(read_err(
            &resolved,
            &home,
            "Core does not offer machine.exec for remote HTML preview",
        ));
    }
    let mut skip_blocks = 0usize;
    let mut expected_total: Option<usize> = None;
    let mut final_path = resolved.clone();
    let mut collected: Vec<u8> = Vec::new();
    let max_chunks = MAX_REMOTE_HTML_BYTES.div_ceil(REMOTE_BLOCK_BYTES * REMOTE_CHUNK_BLOCKS) + 1;

    for _ in 0..max_chunks {
        let argv = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            EXEC_HTML_CHUNK_SCRIPT.to_owned(),
            "sh".to_owned(),
            req.raw_path.clone(),
            req.cwd.clone().unwrap_or_default(),
            MAX_REMOTE_HTML_BYTES.to_string(),
            skip_blocks.to_string(),
            REMOTE_CHUNK_BLOCKS.to_string(),
        ];
        let params = json!({
            "argv": argv,
            "on": req.machine,
            "timeout": HTML_TIMEOUT.as_secs_f64(),
        });
        let result = conn
            .call_timeout("machine.exec", Some(params), HTML_TIMEOUT)
            .await
            .map_err(|err| {
                let msg = if is_method_unavailable(&err) {
                    "Core denied or does not offer machine.exec".into()
                } else {
                    err.to_string()
                };
                read_err(&final_path, &home, msg)
            })?;
        if result["timed_out"].as_bool().unwrap_or(false) {
            return Err(read_err(
                &final_path,
                &home,
                "Timed out loading remote HTML",
            ));
        }
        if result["truncated"].as_bool().unwrap_or(false) {
            return Err(read_err(
                &final_path,
                &home,
                format!(
                    "Remote HTML exceeds {} transfer limit",
                    format_byte_size(MAX_REMOTE_HTML_BYTES)
                ),
            ));
        }
        let Some(stdout) = result["stdout"].as_str().and_then(base64_decode) else {
            return Err(read_err(
                &final_path,
                &home,
                "Failed to decode remote HTML stream",
            ));
        };
        let (total, path, body) = parse_remote_html_chunk(&stdout, &final_path, &home)?;
        final_path = path;
        let total = *expected_total.get_or_insert(total);
        if collected.len().saturating_add(body.len()) > MAX_REMOTE_HTML_BYTES {
            return Err(read_err(
                &final_path,
                &home,
                format!(
                    "Remote HTML exceeds {} preview limit",
                    format_byte_size(MAX_REMOTE_HTML_BYTES)
                ),
            ));
        }
        collected.extend_from_slice(body);
        if collected.len() >= total || body.is_empty() {
            break;
        }
        skip_blocks += REMOTE_CHUNK_BLOCKS;
    }

    let path_clone = final_path.clone();
    let home_clone = home.clone();
    tokio::task::spawn_blocking(move || {
        let loaded = build_loaded_html(&path_clone, collected, None);
        Ok(LoadedPreview {
            resolved_path: path_clone,
            home: home_clone,
            content: PreviewContent::Html(Box::new(loaded)),
        })
    })
    .await
    .unwrap_or_else(|err| Err(read_err(&final_path, &home, err.to_string())))
}

fn parse_remote_html_chunk<'a>(
    bytes: &'a [u8],
    fallback_path: &str,
    home: &Option<String>,
) -> Result<(usize, String, &'a [u8]), ReadError> {
    let Some(nl) = bytes.iter().position(|&b| b == b'\n') else {
        return Err(read_err(
            fallback_path,
            home,
            "Unexpected response while loading HTML",
        ));
    };
    let header = String::from_utf8_lossy(&bytes[..nl]);
    let parts: Vec<&str> = header.splitn(4, '\t').collect();
    if parts.first() == Some(&"ERR") {
        let path = parts
            .get(2)
            .filter(|s| !s.is_empty())
            .copied()
            .unwrap_or(fallback_path);
        let msg = match parts.get(1).copied().unwrap_or("") {
            "not_found" => "File not found".to_owned(),
            "is_dir" => "Directories cannot be previewed".to_owned(),
            "not_regular" => "Special files cannot be previewed".to_owned(),
            "permission" => "Permission denied".to_owned(),
            "too_large" => {
                let sz = parts
                    .get(3)
                    .and_then(|s| s.parse::<usize>().ok())
                    .map(format_byte_size)
                    .unwrap_or_else(|| "oversized".to_owned());
                format!(
                    "HTML file is too large to preview ({sz}, limit {})",
                    format_byte_size(MAX_REMOTE_HTML_BYTES)
                )
            }
            _ => "Unable to load HTML".to_owned(),
        };
        return Err(read_err(path, home, msg));
    }
    if parts.first() != Some(&"OK") {
        return Err(read_err(fallback_path, home, "Unable to load HTML"));
    }
    let total = parts
        .get(1)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let path = parts
        .get(2)
        .filter(|s| !s.is_empty())
        .copied()
        .unwrap_or(fallback_path)
        .to_owned();
    Ok((total, path, &bytes[nl + 1..]))
}

pub(super) fn build_loaded_html(
    resolved: &str,
    raw_bytes: Vec<u8>,
    local_base_dir: Option<&Path>,
) -> LoadedHtml {
    let file_bytes = raw_bytes.len();
    let text = String::from_utf8_lossy(&raw_bytes);
    let parsed = parse_html(&text);

    let source_display = sanitize_html_source_for_display(&text, MAX_PREVIEW_BYTES + 1);
    let source_preview =
        build_loaded_preview(resolved.to_owned(), None, &source_display, 1, 0, false);
    let (source_lines, source_total_lines, source_truncated) = match source_preview.content {
        PreviewContent::Text {
            lines,
            total_lines,
            truncated,
            ..
        } => (lines, total_lines, truncated),
        _ => (Vec::new(), 0, false),
    };

    let mut figures = Vec::new();
    let mut local_rel_budget = MAX_LOCAL_REL_IMAGES_TOTAL;
    for img in parsed.images {
        let encoded_bytes = match img.source {
            ParsedImageSource::Embedded { bytes, .. } => bytes,
            ParsedImageSource::RelativePath(rel) => {
                let Some(base) = local_base_dir else {
                    continue;
                };
                match read_local_relative_image(base, &rel, &mut local_rel_budget) {
                    Some(bytes) => bytes,
                    None => continue,
                }
            }
        };
        figures.push(HtmlFigure {
            section_heading: img.section_heading,
            section_note: img.section_note,
            caption: img.caption,
            encoded_bytes,
        });
    }

    let initial_image = figures
        .first()
        .and_then(|fig| decode_image_bytes(&fig.encoded_bytes, fig.encoded_bytes.len()).ok());
    let fallback_title = resolved.rsplit('/').next().unwrap_or(resolved).to_owned();
    let title = if parsed.title.is_empty() {
        fallback_title
    } else {
        parsed.title
    };

    LoadedHtml {
        title,
        file_bytes,
        reader_lines: parsed.reader_lines,
        source_lines,
        source_total_lines,
        source_truncated,
        figures,
        initial_image,
        raw_html: Arc::new(raw_bytes),
    }
}

fn read_local_relative_image(
    base_dir: &Path,
    rel: &str,
    remaining_budget: &mut usize,
) -> Option<Vec<u8>> {
    let rel_path = Path::new(rel);
    let candidate = if rel_path.is_absolute() {
        rel_path.to_path_buf()
    } else {
        base_dir.join(rel_path)
    };
    let meta = std::fs::metadata(&candidate).ok()?;
    if !meta.is_file() {
        return None;
    }
    let size = usize::try_from(meta.len()).ok()?;
    if size == 0 || size > MAX_LOCAL_REL_IMAGE_BYTES || size > *remaining_budget {
        return None;
    }
    let file = std::fs::File::open(&candidate).ok()?;
    let mut bytes = Vec::with_capacity(size);
    file.take((MAX_LOCAL_REL_IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty()
        || bytes.len() > MAX_LOCAL_REL_IMAGE_BYTES
        || bytes.len() > *remaining_budget
    {
        return None;
    }
    *remaining_budget = remaining_budget.saturating_sub(bytes.len());
    Some(bytes)
}
