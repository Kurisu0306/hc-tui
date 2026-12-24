// Derived from herdr src/kitty_graphics.rs (Apache-2.0).
//! Kitty graphics command bytes for the host terminal.

use std::io::Write as _;

use flate2::{Compression, write::ZlibEncoder};
use hc_vt::KittyFormat;

use super::clip::Clipped;
use crate::selection::base64_encode_into;

/// Raw bytes per upload chunk. A multiple of three, so each chunk encodes
/// to base64 on its own (at most 4,096 base64 characters per APC).
pub(super) const CHUNK_BYTES: usize = 3072;
/// Skip zlib overhead on tiny images where headers outweigh savings.
pub(super) const COMPRESS_MIN_BYTES: usize = 16 * 1024;

const fn format_code(format: KittyFormat) -> u32 {
    match format {
        KittyFormat::Rgb => 24,
        KittyFormat::Rgba => 32,
    }
}

fn compress_zlib(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < COMPRESS_MIN_BYTES {
        return None;
    }
    let mut encoder = ZlibEncoder::new(
        Vec::with_capacity((data.len() / 4).min(256 * 1024)),
        Compression::fast(),
    );
    encoder.write_all(data).ok()?;
    let compressed = encoder.finish().ok()?;
    (compressed.len() < data.len()).then_some(compressed)
}

/// `a=t`: store pixels under `host_id`, split into chunks. Large compressible
/// raw RGB/RGBA streams use RFC 1950 zlib (`o=z`), falling back to raw bytes
/// if compression does not shrink the payload. Quiet (`q=2`), so the host
/// sends no reply into the pane's input.
pub(super) fn upload(
    out: &mut Vec<u8>,
    host_id: u32,
    (width, height): (u32, u32),
    format: KittyFormat,
    data: &[u8],
) {
    if data.is_empty() {
        return;
    }
    let compressed = compress_zlib(data);
    let (payload, zlib) = match compressed.as_deref() {
        Some(z) => (z, true),
        None => (data, false),
    };
    let num_chunks = payload.len().div_ceil(CHUNK_BYTES);
    let b64_len = payload.len().div_ceil(3) * 4;
    out.reserve(b64_len + num_chunks * 16 + 64);

    let mut chunks = payload.chunks(CHUNK_BYTES).peekable();
    let Some(first) = chunks.next() else {
        return;
    };
    let more = u8::from(chunks.peek().is_some());
    let _ = write!(
        out,
        "\x1b_Ga=t,t=d,f={},s={width},v={height},i={host_id},q=2{},m={more};",
        format_code(format),
        if zlib { ",o=z" } else { "" },
    );
    base64_encode_into(out, first);
    out.extend_from_slice(b"\x1b\\");
    while let Some(chunk) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        let _ = write!(out, "\x1b_Gm={more};");
        base64_encode_into(out, chunk);
        out.extend_from_slice(b"\x1b\\");
    }
}

/// `a=p`: show the stored image at a screen cell without moving the cursor.
pub(super) fn place(out: &mut Vec<u8>, host_id: u32, placement_id: u32, z: i32, c: Clipped) {
    let _ = write!(
        out,
        "\x1b[{};{}H\x1b_Ga=p,i={host_id},p={placement_id},c={},r={},z={z},C=1,q=2",
        c.y + 1,
        c.x + 1,
        c.cols,
        c.rows,
    );
    for (key, value) in [
        ("x", c.source_x),
        ("y", c.source_y),
        ("w", c.source_width),
        ("h", c.source_height),
        ("X", c.x_offset),
        ("Y", c.y_offset),
    ] {
        if value > 0 {
            let _ = write!(out, ",{key}={value}");
        }
    }
    out.extend_from_slice(b";\x1b\\");
}

/// Remove one placement; the image stays stored.
pub(super) fn delete_placement(out: &mut Vec<u8>, host_id: u32, placement_id: u32) {
    let _ = write!(out, "\x1b_Ga=d,d=i,i={host_id},p={placement_id},q=2;\x1b\\");
}

/// Remove an image and free its pixels.
pub(super) fn delete_image(out: &mut Vec<u8>, host_id: u32) {
    let _ = write!(out, "\x1b_Ga=d,d=I,i={host_id},q=2;\x1b\\");
}
