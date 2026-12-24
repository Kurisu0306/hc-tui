//! Cross-machine raster image loading and bounded decoding for the Quick
//! Preview modal (PNG, JPEG, GIF, WebP, BMP).

use std::io::{Cursor, Read};
use std::time::Duration;

use hc_proto::client::Client;
use image::imageops::FilterType;
use image::{ImageFormat, ImageReader, Limits};
use serde_json::json;

use super::file_preview_worker::{
    LoadedPreview, PreviewContent, ReadError, ReadRequest, is_method_unavailable,
};
use crate::selection::base64_decode;

/// Maximum remote image payload (fits inside `machine.exec`'s 8 MiB stdout cap).
pub(super) const MAX_REMOTE_IMAGE_BYTES: usize = 7 * 1024 * 1024;
/// Maximum local image payload when reading directly from the local filesystem.
pub(super) const MAX_LOCAL_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// Decompression-bomb guards for decoded image dimensions and allocation size.
const MAX_DECODED_EDGE: u32 = 8192;
const MAX_DECODED_ALLOC: u64 = 64 * 1024 * 1024;
/// Upper display resolution for preview RGBA pixels (preserves aspect ratio).
const MAX_DISPLAY_WIDTH: u32 = 1920;
const MAX_DISPLAY_HEIGHT: u32 = 1080;
/// Timeout for remote image transfer over `machine.exec`.
const IMAGE_TIMEOUT: Duration = Duration::from_secs(12);

/// POSIX `sh -c` reader for remote images (`$1` path, `$2` cwd, `$3` max bytes).
pub(super) const EXEC_IMAGE_SCRIPT: &str = r#"p="$1"; cwd="$2"; cap="$3"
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
cat < "$p" 2>/dev/null"#;

/// Decoded RGBA image ready for either Kitty graphics or half-block rendering.
#[derive(Clone)]
pub(crate) struct LoadedImage {
    pub format_label: &'static str,
    pub orig_width: u32,
    pub orig_height: u32,
    pub width: u32,
    pub height: u32,
    pub file_bytes: usize,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for LoadedImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedImage")
            .field("format_label", &self.format_label)
            .field("orig", &(self.orig_width, self.orig_height))
            .field("display", &(self.width, self.height))
            .field("file_bytes", &self.file_bytes)
            .finish()
    }
}

/// Formats human-readable byte sizes (`512 B`, `342 KiB`, `2.4 MiB`).
pub(crate) fn format_byte_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KiB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Loads an image file directly from the local filesystem when targeting the
/// local core's own machine, otherwise streams it via `machine.exec`.
pub(super) async fn load_image(
    conn: Option<&Client>,
    req: &ReadRequest,
    resolved: String,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    if req.local_fallback {
        return load_local_image(resolved, home).await;
    }
    let Some(conn) = conn else {
        return Err(ReadError {
            resolved_path: resolved,
            home,
            message: "Remote image preview requires a live core connection".into(),
        });
    };
    load_remote_image(conn, req, resolved, home).await
}

async fn load_local_image(
    resolved: String,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    let path = resolved.clone();
    let home_clone = home.clone();
    tokio::task::spawn_blocking(move || load_local_image_sync(&path, home_clone))
        .await
        .unwrap_or_else(|err| {
            Err(ReadError {
                resolved_path: resolved,
                home,
                message: err.to_string(),
            })
        })
}

fn load_local_image_sync(resolved: &str, home: Option<String>) -> Result<LoadedPreview, ReadError> {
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
    if file_size > MAX_LOCAL_IMAGE_BYTES {
        return Err(ReadError {
            resolved_path: resolved.to_owned(),
            home,
            message: format!(
                "Image is too large to preview ({}, limit {})",
                format_byte_size(file_size),
                format_byte_size(MAX_LOCAL_IMAGE_BYTES)
            ),
        });
    }
    let file = std::fs::File::open(resolved).map_err(|err| ReadError {
        resolved_path: resolved.to_owned(),
        home: home.clone(),
        message: err.to_string(),
    })?;
    let mut bytes = Vec::with_capacity(file_size.min(MAX_LOCAL_IMAGE_BYTES + 1));
    file.take((MAX_LOCAL_IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|err| ReadError {
            resolved_path: resolved.to_owned(),
            home: home.clone(),
            message: err.to_string(),
        })?;
    if bytes.len() > MAX_LOCAL_IMAGE_BYTES {
        return Err(ReadError {
            resolved_path: resolved.to_owned(),
            home,
            message: format!(
                "Image exceeds {} preview limit",
                format_byte_size(MAX_LOCAL_IMAGE_BYTES)
            ),
        });
    }
    let image = decode_image_bytes(&bytes, bytes.len()).map_err(|msg| ReadError {
        resolved_path: resolved.to_owned(),
        home: home.clone(),
        message: msg,
    })?;
    Ok(LoadedPreview {
        resolved_path: resolved.to_owned(),
        home,
        content: PreviewContent::Image(image),
    })
}

async fn load_remote_image(
    conn: &Client,
    req: &ReadRequest,
    resolved: String,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    if conn.explain_unavailable("machine.exec").is_some() {
        return Err(ReadError {
            resolved_path: resolved,
            home,
            message: "Core does not offer machine.exec for remote image preview".into(),
        });
    }
    let argv = vec![
        "sh".to_owned(),
        "-c".to_owned(),
        EXEC_IMAGE_SCRIPT.to_owned(),
        "sh".to_owned(),
        req.raw_path.clone(),
        req.cwd.clone().unwrap_or_default(),
        MAX_REMOTE_IMAGE_BYTES.to_string(),
    ];
    let params = json!({
        "argv": argv,
        "on": req.machine,
        "timeout": IMAGE_TIMEOUT.as_secs_f64(),
    });
    let result = conn
        .call_timeout("machine.exec", Some(params), IMAGE_TIMEOUT)
        .await
        .map_err(|err| ReadError {
            resolved_path: resolved.clone(),
            home: home.clone(),
            message: if is_method_unavailable(&err) {
                "Core denied or does not offer machine.exec".into()
            } else {
                err.to_string()
            },
        })?;
    if result["timed_out"].as_bool().unwrap_or(false) {
        return Err(ReadError {
            resolved_path: resolved,
            home,
            message: "Timed out loading remote image".into(),
        });
    }
    if result["truncated"].as_bool().unwrap_or(false) {
        return Err(ReadError {
            resolved_path: resolved,
            home,
            message: format!(
                "Remote image exceeds {} transfer limit",
                format_byte_size(MAX_REMOTE_IMAGE_BYTES)
            ),
        });
    }
    let Some(bytes) = result["stdout"].as_str().and_then(base64_decode) else {
        return Err(ReadError {
            resolved_path: resolved,
            home,
            message: "Failed to decode remote image stream".into(),
        });
    };
    let resolved_clone = resolved.clone();
    let home_clone = home.clone();
    tokio::task::spawn_blocking(move || {
        parse_exec_image_payload(&bytes, &resolved_clone, home_clone)
    })
    .await
    .unwrap_or_else(|err| {
        Err(ReadError {
            resolved_path: resolved,
            home,
            message: err.to_string(),
        })
    })
}

fn parse_exec_image_payload(
    bytes: &[u8],
    fallback_path: &str,
    home: Option<String>,
) -> Result<LoadedPreview, ReadError> {
    let Some(nl) = bytes.iter().position(|&b| b == b'\n') else {
        return Err(ReadError {
            resolved_path: fallback_path.to_owned(),
            home,
            message: "Unexpected response while loading image".into(),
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
                    "Image is too large to preview ({sz}, limit {})",
                    format_byte_size(MAX_REMOTE_IMAGE_BYTES)
                )
            }
            _ => "Unable to load image".to_owned(),
        };
        return Err(ReadError {
            resolved_path: path.to_owned(),
            home,
            message: msg,
        });
    }
    if parts.first() != Some(&"OK") {
        return Err(ReadError {
            resolved_path: fallback_path.to_owned(),
            home,
            message: "Unable to load image".into(),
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
    let file_bytes = total_bytes.max(body.len());
    let image = decode_image_bytes(body, file_bytes).map_err(|msg| ReadError {
        resolved_path: path.to_owned(),
        home: home.clone(),
        message: msg,
    })?;
    Ok(LoadedPreview {
        resolved_path: path.to_owned(),
        home,
        content: PreviewContent::Image(image),
    })
}

pub(super) fn decode_image_bytes(bytes: &[u8], file_bytes: usize) -> Result<LoadedImage, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|err| format!("Failed to read image header: {err}"))?;
    let format_label = match reader.format() {
        Some(ImageFormat::Png) => "PNG",
        Some(ImageFormat::Jpeg) => "JPG",
        Some(ImageFormat::Gif) => "GIF",
        Some(ImageFormat::WebP) => "WEBP",
        Some(ImageFormat::Bmp) => "BMP",
        _ => return Err("Unsupported or corrupted image file".into()),
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODED_EDGE);
    limits.max_image_height = Some(MAX_DECODED_EDGE);
    limits.max_alloc = Some(MAX_DECODED_ALLOC);
    reader.limits(limits);

    let decoded = reader
        .decode()
        .map_err(|err| format!("Failed to decode image: {err}"))?;
    let (orig_width, orig_height) = (decoded.width(), decoded.height());
    if orig_width == 0 || orig_height == 0 {
        return Err("Image has zero dimensions".into());
    }
    let fitted = if orig_width > MAX_DISPLAY_WIDTH || orig_height > MAX_DISPLAY_HEIGHT {
        decoded.resize(MAX_DISPLAY_WIDTH, MAX_DISPLAY_HEIGHT, FilterType::Triangle)
    } else {
        decoded
    };
    let rgba_img = fitted.to_rgba8();
    let (width, height) = rgba_img.dimensions();
    Ok(LoadedImage {
        format_label,
        orig_width,
        orig_height,
        width,
        height,
        file_bytes,
        rgba: rgba_img.into_raw(),
    })
}
