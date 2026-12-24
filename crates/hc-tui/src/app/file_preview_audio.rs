//! Cross-machine audio loading for the Quick Preview modal (local direct read
//! and chunked remote `machine.exec` transfer).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use hc_proto::client::Client;
use serde_json::json;

use super::file_preview_audio_decode::{decode_audio_bytes, path_extension};
use super::file_preview_image::format_byte_size;
use super::file_preview_worker::{
    LoadedPreview, PreviewContent, ReadError, ReadRequest, is_method_unavailable,
};
use crate::selection::base64_decode;

/// Maximum local audio payload when reading directly from the local filesystem.
pub(super) const MAX_LOCAL_AUDIO_BYTES: usize = 64 * 1024 * 1024;
/// Maximum remote audio payload fetched in bounded chunks over `machine.exec`.
pub(super) const MAX_REMOTE_AUDIO_BYTES: usize = 24 * 1024 * 1024;
/// Block size (`64 KiB`) and blocks per chunk (`6 MiB`, under `machine.exec`'s 8 MiB cap).
const REMOTE_BLOCK_BYTES: usize = 65_536;
const REMOTE_CHUNK_BLOCKS: usize = 96;
/// Number of normalized peak bins generated for the modal waveform chart.
pub(crate) const WAVEFORM_BINS: usize = 128;
/// Per-chunk timeout for remote audio transfers over `machine.exec`.
const AUDIO_TIMEOUT: Duration = Duration::from_secs(15);

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// POSIX `sh -c` chunked reader for remote audio (`$1` path, `$2` cwd, `$3` max
/// bytes, `$4` skip blocks of 64 KiB, `$5` block count).
pub(super) const EXEC_AUDIO_CHUNK_SCRIPT: &str = r#"p="$1"; cwd="$2"; cap="$3"; skip="$4"; count="$5"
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

/// RAII handle for a private (`0600`) temporary decoded audio file.
#[derive(Debug)]
pub(crate) struct TempAudioFile {
    path: PathBuf,
}

impl TempAudioFile {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempAudioFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Allocates a unique `0600` temporary audio file under `std::env::temp_dir()`.
pub(crate) fn create_private_temp_file(
    ext: &str,
) -> Result<(TempAudioFile, std::fs::File), String> {
    let dir = std::env::temp_dir();
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("hc-tui-audio-{pid}-{seq}.{ext}"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(file) => return Ok((TempAudioFile { path }, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("Failed to create temporary audio file: {err}")),
        }
    }
    Err("Failed to allocate unique temporary audio file".into())
}

/// Decoded audio metadata, waveform bins, and RAII temporary `s16le` PCM file.
#[derive(Clone)]
pub(crate) struct LoadedAudio {
    pub format_label: &'static str,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_ms: u64,
    pub file_bytes: usize,
    pub pcm_bytes: u64,
    pub waveform: Vec<u8>,
    pcm_file: Arc<TempAudioFile>,
}

impl LoadedAudio {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        format_label: &'static str,
        sample_rate: u32,
        channels: u16,
        duration_ms: u64,
        file_bytes: usize,
        pcm_bytes: u64,
        waveform: Vec<u8>,
        pcm_file: Arc<TempAudioFile>,
    ) -> Self {
        Self {
            format_label,
            sample_rate,
            channels,
            duration_ms,
            file_bytes,
            pcm_bytes,
            waveform,
            pcm_file,
        }
    }

    pub(crate) fn pcm_path(&self) -> &Path {
        self.pcm_file.path()
    }
}

impl std::fmt::Debug for LoadedAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedAudio")
            .field("format_label", &self.format_label)
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .field("duration_ms", &self.duration_ms)
            .field("file_bytes", &self.file_bytes)
            .field("pcm_bytes", &self.pcm_bytes)
            .finish()
    }
}

/// Loads an audio file directly from the local filesystem when targeting the
/// local core's own machine, otherwise fetches it in chunks via `machine.exec`.
pub(super) async fn load_audio(
    conn: Option<&Client>,
    req: &ReadRequest,
    resolved: String,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    if req.local_fallback {
        return load_local_audio(resolved, home).await;
    }
    let Some(conn) = conn else {
        return Err(ReadError {
            resolved_path: resolved,
            home,
            message: "Remote audio preview requires a live core connection".into(),
        });
    };
    load_remote_audio(conn, req, resolved, home).await
}

async fn load_local_audio(
    resolved: String,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    let path = resolved.clone();
    let home_clone = home.clone();
    tokio::task::spawn_blocking(move || load_local_audio_sync(&path, home_clone))
        .await
        .unwrap_or_else(|err| {
            Err(ReadError {
                resolved_path: resolved,
                home,
                message: err.to_string(),
            })
        })
}

fn load_local_audio_sync(resolved: &str, home: Option<String>) -> Result<LoadedPreview, ReadError> {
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
    let file_size = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    if file_size > MAX_LOCAL_AUDIO_BYTES {
        return Err(ReadError {
            resolved_path: resolved.to_owned(),
            home,
            message: format!(
                "Audio file is too large to preview ({}, limit {})",
                format_byte_size(file_size),
                format_byte_size(MAX_LOCAL_AUDIO_BYTES)
            ),
        });
    }
    let file = std::fs::File::open(resolved).map_err(|err| ReadError {
        resolved_path: resolved.to_owned(),
        home: home.clone(),
        message: err.to_string(),
    })?;
    let mut bytes = Vec::with_capacity(file_size.min(MAX_LOCAL_AUDIO_BYTES + 1));
    file.take((MAX_LOCAL_AUDIO_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|err| ReadError {
            resolved_path: resolved.to_owned(),
            home: home.clone(),
            message: err.to_string(),
        })?;
    if bytes.len() > MAX_LOCAL_AUDIO_BYTES {
        return Err(ReadError {
            resolved_path: resolved.to_owned(),
            home,
            message: format!(
                "Audio file exceeds {} preview limit",
                format_byte_size(MAX_LOCAL_AUDIO_BYTES)
            ),
        });
    }
    let file_bytes = bytes.len();
    let ext = path_extension(resolved);
    let audio = decode_audio_bytes(bytes, file_bytes, ext).map_err(|msg| ReadError {
        resolved_path: resolved.to_owned(),
        home: home.clone(),
        message: msg,
    })?;
    Ok(LoadedPreview {
        resolved_path: resolved.to_owned(),
        home,
        content: PreviewContent::Audio(audio),
    })
}

async fn load_remote_audio(
    conn: &Client,
    req: &ReadRequest,
    resolved: String,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    if conn.explain_unavailable("machine.exec").is_some() {
        return Err(ReadError {
            resolved_path: resolved,
            home,
            message: "Core does not offer machine.exec for remote audio preview".into(),
        });
    }
    let mut accumulated = Vec::new();
    let mut final_path = resolved.clone();
    let mut total_size = 0usize;
    let max_chunks = MAX_REMOTE_AUDIO_BYTES.div_ceil(REMOTE_CHUNK_BLOCKS * REMOTE_BLOCK_BYTES);

    for chunk_idx in 0..max_chunks {
        let skip_blocks = chunk_idx * REMOTE_CHUNK_BLOCKS;
        let payload = fetch_remote_chunk(conn, req, &final_path, &home, skip_blocks).await?;
        let (chunk_total, chunk_path, body) =
            parse_exec_chunk_header(&payload, &final_path, &home)?;
        final_path = chunk_path;
        if chunk_idx == 0 {
            total_size = chunk_total;
            accumulated.reserve(total_size.min(MAX_REMOTE_AUDIO_BYTES));
        }
        if body.is_empty() {
            break;
        }
        if accumulated.len().saturating_add(body.len()) > MAX_REMOTE_AUDIO_BYTES {
            return Err(ReadError {
                resolved_path: final_path,
                home,
                message: format!(
                    "Remote audio exceeds {} transfer limit",
                    format_byte_size(MAX_REMOTE_AUDIO_BYTES)
                ),
            });
        }
        accumulated.extend_from_slice(body);
        if accumulated.len() >= total_size {
            break;
        }
    }

    let file_bytes = total_size.max(accumulated.len());
    let path_for_decode = final_path.clone();
    let home_clone = home.clone();
    tokio::task::spawn_blocking(move || {
        let ext = path_extension(&path_for_decode);
        let audio = decode_audio_bytes(accumulated, file_bytes, ext).map_err(|msg| ReadError {
            resolved_path: path_for_decode.clone(),
            home: home_clone.clone(),
            message: msg,
        })?;
        Ok(LoadedPreview {
            resolved_path: path_for_decode,
            home: home_clone,
            content: PreviewContent::Audio(audio),
        })
    })
    .await
    .unwrap_or_else(|err| {
        Err(ReadError {
            resolved_path: final_path,
            home,
            message: err.to_string(),
        })
    })
}

async fn fetch_remote_chunk(
    conn: &Client,
    req: &ReadRequest,
    resolved: &str,
    home: &Option<String>,
    skip_blocks: usize,
) -> Result<Vec<u8>, ReadError> {
    let argv = vec![
        "sh".to_owned(),
        "-c".to_owned(),
        EXEC_AUDIO_CHUNK_SCRIPT.to_owned(),
        "sh".to_owned(),
        req.raw_path.clone(),
        req.cwd.clone().unwrap_or_default(),
        MAX_REMOTE_AUDIO_BYTES.to_string(),
        skip_blocks.to_string(),
        REMOTE_CHUNK_BLOCKS.to_string(),
    ];
    let params = json!({
        "argv": argv,
        "on": req.machine,
        "timeout": AUDIO_TIMEOUT.as_secs_f64(),
    });
    let result = conn
        .call_timeout("machine.exec", Some(params), AUDIO_TIMEOUT)
        .await
        .map_err(|err| ReadError {
            resolved_path: resolved.to_owned(),
            home: home.clone(),
            message: if is_method_unavailable(&err) {
                "Core denied or does not offer machine.exec".into()
            } else {
                err.to_string()
            },
        })?;
    if result["timed_out"].as_bool().unwrap_or(false) {
        return Err(ReadError {
            resolved_path: resolved.to_owned(),
            home: home.clone(),
            message: "Timed out loading remote audio".into(),
        });
    }
    if result["truncated"].as_bool().unwrap_or(false) {
        return Err(ReadError {
            resolved_path: resolved.to_owned(),
            home: home.clone(),
            message: format!(
                "Remote audio chunk exceeded {} transfer limit",
                format_byte_size(REMOTE_CHUNK_BLOCKS * REMOTE_BLOCK_BYTES)
            ),
        });
    }
    result["stdout"]
        .as_str()
        .and_then(base64_decode)
        .ok_or_else(|| ReadError {
            resolved_path: resolved.to_owned(),
            home: home.clone(),
            message: "Failed to decode remote audio stream".into(),
        })
}

fn parse_exec_chunk_header<'a>(
    bytes: &'a [u8],
    fallback_path: &str,
    home: &Option<String>,
) -> Result<(usize, String, &'a [u8]), ReadError> {
    let Some(nl) = bytes.iter().position(|&b| b == b'\n') else {
        return Err(ReadError {
            resolved_path: fallback_path.to_owned(),
            home: home.clone(),
            message: "Unexpected response while loading audio".into(),
        });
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
                    "Audio file is too large to preview ({sz}, limit {})",
                    format_byte_size(MAX_REMOTE_AUDIO_BYTES)
                )
            }
            _ => "Unable to load audio".to_owned(),
        };
        return Err(ReadError {
            resolved_path: path.to_owned(),
            home: home.clone(),
            message: msg,
        });
    }
    if parts.first() != Some(&"OK") {
        return Err(ReadError {
            resolved_path: fallback_path.to_owned(),
            home: home.clone(),
            message: "Unable to load audio".into(),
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
    Ok((total_bytes, path.to_owned(), &bytes[nl + 1..]))
}
