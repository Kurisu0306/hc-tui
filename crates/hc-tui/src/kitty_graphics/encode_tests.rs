//! Protocol round-trip and compression tests for the Kitty graphics encoder.

use std::io::Read as _;

use flate2::read::ZlibDecoder;
use hc_vt::{KittyFormat, Vt};

use super::encode::{CHUNK_BYTES, COMPRESS_MIN_BYTES, upload};
use crate::selection::base64_decode;

/// Parses `ESC_G<control>;<b64>ESC\` chunks from `bytes` and returns
/// `(first_control, decoded_payload_bytes, chunk_count)`.
fn parse_upload_stream(bytes: &[u8]) -> (String, Vec<u8>, usize) {
    let text = std::str::from_utf8(bytes).expect("kitty commands are ASCII");
    let mut rest = text;
    let mut first_control = None;
    let mut payload = Vec::new();
    let mut chunks = 0usize;
    while !rest.is_empty() {
        let after_start = rest.strip_prefix("\x1b_G").expect("APC start");
        let (body, tail) = after_start.split_once("\x1b\\").expect("APC ST");
        let (control, b64) = body.split_once(';').expect("control/payload separator");
        assert!(
            b64.len() <= 4096,
            "chunk {chunks} exceeded 4096 base64 chars: {}",
            b64.len()
        );
        if first_control.is_none() {
            first_control = Some(control.to_owned());
        }
        payload.extend_from_slice(&base64_decode(b64).expect("valid base64"));
        chunks += 1;
        rest = tail;
    }
    (first_control.expect("at least one chunk"), payload, chunks)
}

/// Feeds emitted upload bytes into a fresh graphics-enabled `Vt` and verifies
/// exact decoded pixels, zero unexpected replies, and unchanged cursor/mouse modes.
fn roundtrip_through_vt(
    host_id: u32,
    width: u32,
    height: u32,
    format: KittyFormat,
    pixels: &[u8],
    expect_zlib: bool,
) {
    let mut encoded = Vec::new();
    upload(&mut encoded, host_id, (width, height), format, pixels);

    let (control, wire_payload, chunks) = parse_upload_stream(&encoded);
    assert_eq!(control.contains(",o=z,"), expect_zlib, "control: {control}");
    assert!(control.contains(",q=2,"), "quiet flag missing: {control}");
    assert!(chunks >= 1);

    let decoded = if expect_zlib {
        let mut out = Vec::new();
        ZlibDecoder::new(wire_payload.as_slice())
            .read_to_end(&mut out)
            .expect("valid RFC 1950 zlib stream");
        out
    } else {
        wire_payload
    };
    assert_eq!(decoded, pixels, "independent decode mismatch");

    let mut vt = Vt::new(80, 24, 0);
    vt.enable_kitty_graphics().unwrap();
    vt.feed(b"\x1b[?1003;1006h\x1b[5;7H");
    let before_cursor = vt.frame(0).unwrap().cursor.position;
    let _ = vt.take_replies().unwrap();

    vt.feed(&encoded);

    assert!(
        vt.take_replies().unwrap().is_empty(),
        "q=2 upload must not produce terminal replies"
    );
    assert_eq!(
        vt.frame(0).unwrap().cursor.position,
        before_cursor,
        "upload must not move cursor"
    );
    assert!(vt.mode(1003).unwrap());
    assert!(vt.mode(1006).unwrap());

    let stored = vt
        .kitty_image(host_id)
        .expect("libghostty must store uploaded image");
    assert_eq!(stored.info.width, width);
    assert_eq!(stored.info.height, height);
    assert_eq!(stored.info.format, format);
    assert_eq!(stored.data, pixels, "libghostty decoded pixels mismatch");
}

#[test]
fn large_compressible_rgba_and_rgb_use_zlib_and_roundtrip_through_vt() {
    // 256x128 RGBA = 128 KiB (well over both 16 KiB threshold and 32 KiB deflate window).
    let mut rgba = Vec::with_capacity(256 * 128 * 4);
    for y in 0..128u32 {
        for x in 0..256u32 {
            rgba.extend_from_slice(&[(x / 8) as u8, (y / 4) as u8, 42, 255]);
        }
    }
    roundtrip_through_vt(10_000, 256, 128, KittyFormat::Rgba, &rgba, true);

    // 200x100 RGB = 60 KiB.
    let mut rgb = Vec::with_capacity(200 * 100 * 3);
    for y in 0..100u32 {
        for x in 0..200u32 {
            rgb.extend_from_slice(&[(x % 16) as u8, (y % 16) as u8, 99]);
        }
    }
    roundtrip_through_vt(10_001, 200, 100, KittyFormat::Rgb, &rgb, true);
}

#[test]
fn compressed_stream_exceeding_multiple_chunks_and_deflate_window_roundtrips() {
    // Mix structured + pseudo-random blocks so compressed output spans multiple
    // 3072-byte chunks (> 12 KiB compressed) while still shrinking raw (> 64 KiB).
    let width = 256u32;
    let height = 96u32;
    let mut state = 0x1234_5678_9abc_def0u64;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            if y < 16 {
                // High-entropy band forces > 12 KiB compressed stream (4+ chunks).
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                pixels.extend_from_slice(&(state as u32).to_le_bytes());
            } else {
                // Compressible UI band makes total zlib size well below raw.
                pixels.extend_from_slice(&[(x & 0xf0) as u8, (y & 0xf0) as u8, 20, 255]);
            }
        }
    }
    let mut encoded = Vec::new();
    upload(
        &mut encoded,
        10_002,
        (width, height),
        KittyFormat::Rgba,
        &pixels,
    );
    let (_, _, chunks) = parse_upload_stream(&encoded);
    assert!(chunks > 3, "expected multi-chunk zlib stream, got {chunks}");
    roundtrip_through_vt(10_002, width, height, KittyFormat::Rgba, &pixels, true);
}

#[test]
fn small_and_incompressible_uploads_fall_back_to_raw_and_roundtrip() {
    // Under COMPRESS_MIN_BYTES: exact chunk boundaries 3071, 3072, 3073 bytes.
    // Use RGB (3 bytes/px) or RGBA (4 bytes/px) lengths around CHUNK_BYTES.
    // 1024x1 RGB = 3072 bytes; 1025x1 RGB = 3075 bytes.
    for &(w, h, fmt) in &[
        (1023, 1, KittyFormat::Rgb), // 3069 (< 3072)
        (1024, 1, KittyFormat::Rgb), // 3072 (== CHUNK_BYTES)
        (1025, 1, KittyFormat::Rgb), // 3075 (> 3072)
        (768, 1, KittyFormat::Rgba), // 3072 (== CHUNK_BYTES)
        (769, 1, KittyFormat::Rgba), // 3076 (> 3072)
    ] {
        let bpp = match fmt {
            KittyFormat::Rgb => 3,
            KittyFormat::Rgba => 4,
        };
        let pixels = vec![0x5a; (w * h * bpp) as usize];
        assert!(pixels.len() < COMPRESS_MIN_BYTES);
        roundtrip_through_vt(10_010, w, h, fmt, &pixels, false);
    }

    // Raw chunk-boundary sanity: 3071, 3072, 3073 bytes produce 1, 1, 2 chunks.
    for (len, expected_chunks) in [(CHUNK_BYTES - 1, 1), (CHUNK_BYTES, 1), (CHUNK_BYTES + 1, 2)] {
        let mut encoded = Vec::new();
        upload(
            &mut encoded,
            10_020,
            (len as u32, 1),
            KittyFormat::Rgb,
            &vec![7; len],
        );
        let (_, payload, chunks) = parse_upload_stream(&encoded);
        assert_eq!(chunks, expected_chunks, "len={len}");
        assert_eq!(payload.len(), len);
    }

    // High-entropy payload >= COMPRESS_MIN_BYTES cannot shrink with zlib: must fall back to raw.
    let mut state = 0xfedc_ba98_7654_3210u64;
    let mut noisy = Vec::with_capacity(64 * 64 * 4 + 4096);
    for _ in 0..(64 * 80) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        noisy.extend_from_slice(&(state as u32).to_le_bytes());
    }
    assert!(noisy.len() >= COMPRESS_MIN_BYTES);
    roundtrip_through_vt(10_030, 64, 80, KittyFormat::Rgba, &noisy, false);
}
