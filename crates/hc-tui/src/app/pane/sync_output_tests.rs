use super::*;

fn split() -> SyncOutput {
    SyncOutput::default()
}

/// One frame written in pieces: only the reset releases it, and the
/// released bytes are the whole frame in wire order.
#[test]
fn a_frame_in_pieces_is_released_at_the_reset() {
    let mut sync = split();
    let now = Instant::now();
    assert_eq!(
        sync.push(b"\x1b[?2026h\x1b[H\x1b[2J", now, SYNC_OUTPUT_MAX_HELD),
        b"\x1b[?2026h"
    );
    assert!(sync.holding());
    assert!(
        sync.push(b"half the rows", now, SYNC_OUTPUT_MAX_HELD)
            .is_empty()
    );
    assert!(
        sync.push(b" the rest", now, SYNC_OUTPUT_MAX_HELD)
            .is_empty()
    );
    assert_eq!(
        sync.push(b"\x1b[?2026l", now, SYNC_OUTPUT_MAX_HELD),
        b"\x1b[H\x1b[2Jhalf the rows the rest\x1b[?2026l"
    );
    assert!(!sync.holding());
}

/// `2026l` then the next frame's `2026h` in one chunk: the complete
/// first frame is fed, and the second one starts holding.
#[test]
fn two_frames_in_one_chunk_feed_through_the_first_reset() {
    let mut sync = split();
    let now = Instant::now();
    let chunk = b"\x1b[?2026hfirst\x1b[?2026l\x1b[?2026hsecond";
    assert_eq!(
        sync.push(chunk, now, SYNC_OUTPUT_MAX_HELD),
        b"\x1b[?2026hfirst\x1b[?2026l\x1b[?2026h"
    );
    assert!(sync.holding());
    assert_eq!(
        sync.push(b"\x1b[?2026l", now, SYNC_OUTPUT_MAX_HELD),
        b"second\x1b[?2026l"
    );
}

/// A marker split across chunks is bridged, never fed early and never
/// mistaken for something else.
#[test]
fn a_marker_split_across_chunks_is_bridged() {
    let mut sync = split();
    let now = Instant::now();
    assert_eq!(
        sync.push(b"\x1b[?2026hframe\x1b[?20", now, SYNC_OUTPUT_MAX_HELD),
        b"\x1b[?2026h"
    );
    assert!(sync.holding());
    assert_eq!(
        sync.push(b"26l", now, SYNC_OUTPUT_MAX_HELD),
        b"frame\x1b[?2026l"
    );
    assert!(!sync.holding());
}

/// The chunk boundary can fall exactly after the whole 7-byte prefix:
/// the next chunk's `l` must still close the frame, and the `ESC` must
/// not have been fed alone.
#[test]
fn a_split_after_the_whole_prefix_still_closes_the_frame() {
    let mut sync = split();
    let now = Instant::now();
    assert_eq!(
        sync.push(b"\x1b[?2026hframe\x1b[?2026", now, SYNC_OUTPUT_MAX_HELD),
        b"\x1b[?2026h"
    );
    assert_eq!(
        sync.push(b"l", now, SYNC_OUTPUT_MAX_HELD),
        b"frame\x1b[?2026l"
    );
    assert!(!sync.holding());
}

/// A partial prefix that turns out to be another sequence is fed as
/// soon as it is resolved — not swallowed as a marker.
#[test]
fn a_partial_prefix_that_is_not_a_marker_is_fed() {
    let mut sync = split();
    let now = Instant::now();
    assert_eq!(
        sync.push(b"text\x1b[?20", now, SYNC_OUTPUT_MAX_HELD),
        b"text"
    );
    assert_eq!(
        sync.push(b"04hmore", now, SYNC_OUTPUT_MAX_HELD),
        b"\x1b[?2004hmore"
    );
    assert!(!sync.holding());
}

/// A reset with no frame open is just bytes; a repeated set does not
/// restart the hold.
#[test]
fn a_reset_without_a_frame_and_a_repeated_set_are_harmless() {
    let mut sync = split();
    let now = Instant::now();
    assert_eq!(
        sync.push(b"a\x1b[?2026lb", now, SYNC_OUTPUT_MAX_HELD),
        b"a\x1b[?2026lb"
    );
    assert_eq!(
        sync.push(b"\x1b[?2026hone\x1b[?2026h", now, SYNC_OUTPUT_MAX_HELD),
        b"\x1b[?2026h"
    );
    let due = sync.wake().expect("the first set armed the clock");
    let later = now + Duration::from_millis(500);
    assert_eq!(
        sync.push(b"two\x1b[?2026h", later, SYNC_OUTPUT_MAX_HELD),
        b""
    );
    assert_eq!(
        sync.wake(),
        Some(due),
        "repeated begin must not move deadline"
    );
    assert_eq!(
        sync.push(b"three\x1b[?2026l", later, SYNC_OUTPUT_MAX_HELD),
        b"one\x1b[?2026htwo\x1b[?2026hthree\x1b[?2026l"
    );
    assert!(!sync.holding());
}

/// A frame that never resets is released at the timeout, and the
/// clock is `SYNC_OUTPUT_TIMEOUT` from the set.
#[test]
fn the_timeout_releases_a_frame_that_never_resets() {
    let mut sync = split();
    let now = Instant::now();
    sync.push(b"\x1b[?2026hstuck", now, SYNC_OUTPUT_MAX_HELD);
    let due = sync.wake().expect("a hold arms the clock");
    assert_eq!(due, now + SYNC_OUTPUT_TIMEOUT);
    assert_eq!(due, now + Duration::from_secs(1));
    assert!(sync.release(due - Duration::from_millis(1)).is_none());
    assert_eq!(sync.release(due), Some(b"stuck".to_vec()));
    assert!(!sync.holding());
    assert!(sync.release(due).is_none());
}

/// A frame past the byte cap is fed at once, so a hostile program
/// cannot grow the client's memory with one open frame.
#[test]
fn a_frame_past_the_byte_cap_is_fed_immediately() {
    let mut sync = split();
    let now = Instant::now();
    sync.push(b"\x1b[?2026h", now, SYNC_OUTPUT_MAX_HELD);
    let big = vec![b'x'; SYNC_OUTPUT_MAX_HELD];
    assert_eq!(
        sync.push(&big, now, SYNC_OUTPUT_MAX_HELD).len(),
        SYNC_OUTPUT_MAX_HELD
    );
    assert!(!sync.holding());
}

/// Opening marker plus an oversized body in one chunk must enforce the
/// cap immediately rather than waiting for a second chunk.
#[test]
fn a_single_oversized_open_chunk_is_fed_immediately() {
    let mut sync = split();
    let now = Instant::now();
    let mut chunk = b"\x1b[?2026h".to_vec();
    chunk.resize(8 + SYNC_OUTPUT_MAX_HELD, b'a');
    assert_eq!(
        sync.push(&chunk, now, SYNC_OUTPUT_MAX_HELD).len(),
        chunk.len()
    );
    assert!(!sync.holding());
}

/// A closing marker in the chunk that crosses the byte cap closes
/// cleanly instead of triggering an overflow flush.
#[test]
fn a_closing_marker_is_recognized_before_overflow() {
    let mut sync = split();
    let now = Instant::now();
    sync.push(b"\x1b[?2026h", now, SYNC_OUTPUT_MAX_HELD);
    let mut chunk = vec![b'a'; SYNC_OUTPUT_MAX_HELD];
    chunk.extend_from_slice(b"\x1b[?2026l\x1b[?2026hnext");
    let ready = sync.push(&chunk, now, SYNC_OUTPUT_MAX_HELD);
    assert_eq!(ready.len(), SYNC_OUTPUT_MAX_HELD + 16);
    assert!(sync.holding(), "next frame should stay held");
    assert_eq!(
        sync.push(b"\x1b[?2026l", now, SYNC_OUTPUT_MAX_HELD),
        b"next\x1b[?2026l"
    );
}

/// Chunked multi-megabyte graphics frames scan linearly in total bytes,
/// never quadratically from index 0.
#[test]
fn large_chunked_graphics_frame_scans_linearly() {
    let mut sync = split();
    let now = Instant::now();
    let chunk_size = 8 * 1024;
    let chunks = 512; // 4 MiB total
    let body_chunk = vec![b'A'; chunk_size];
    assert_eq!(
        sync.push(b"\x1b[?2026h", now, GRAPHICS_SYNC_OUTPUT_MAX_HELD),
        b"\x1b[?2026h"
    );
    for _ in 0..chunks {
        assert!(
            sync.push(&body_chunk, now, GRAPHICS_SYNC_OUTPUT_MAX_HELD)
                .is_empty()
        );
    }
    assert!(sync.holding());
    let released = sync.push(b"\x1b[?2026l", now, GRAPHICS_SYNC_OUTPUT_MAX_HELD);
    assert_eq!(released.len(), chunks * chunk_size + MARKER_LEN);
    assert!(!sync.holding());
    let total = chunks * chunk_size + 2 * MARKER_LEN;
    let max_expected = total + (chunks + 2) * PREFIX.len();
    assert!(
        sync.scanned_bytes() <= max_expected,
        "scanned {} bytes for {total}-byte frame (limit {max_expected})",
        sync.scanned_bytes()
    );
}

/// Every possible byte split of both markers bridges cleanly.
#[test]
fn every_marker_split_boundary_bridges_cleanly() {
    for split_at in 1..MARKER_LEN {
        let mut sync = split();
        let now = Instant::now();
        let begin = b"\x1b[?2026h";
        let end = b"\x1b[?2026l";
        let mut first = b"pre".to_vec();
        first.extend_from_slice(&begin[..split_at]);
        assert_eq!(sync.push(&first, now, SYNC_OUTPUT_MAX_HELD), b"pre");
        let mut second = begin[split_at..].to_vec();
        second.extend_from_slice(b"body");
        second.extend_from_slice(&end[..split_at]);
        assert_eq!(sync.push(&second, now, SYNC_OUTPUT_MAX_HELD), begin);
        assert!(sync.holding());
        assert_eq!(
            sync.push(&end[split_at..], now, SYNC_OUTPUT_MAX_HELD),
            b"body\x1b[?2026l"
        );
        assert!(!sync.holding());
    }
}
