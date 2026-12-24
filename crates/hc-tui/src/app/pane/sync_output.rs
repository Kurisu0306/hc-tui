// Derived from herdr src/ghostty/terminal and herdr-core
// crates/herdr-core/src/screen_status.rs (Apache-2.0).
//!
//! Synchronized output (DECSET 2026): a program brackets a frame with
//! `CSI ? 2026 h` … `CSI ? 2026 l` so a terminal never shows the frame
//! half written. hc-tui holds the program's bytes between the two markers
//! and feeds them only at the reset, so the pane's VT keeps the last
//! complete frame — cells and cursor — until the frame closes.
//!
//! The hold is bounded twice: a frame that never resets is released after
//! `SYNC_OUTPUT_TIMEOUT` (Ghostty's value) and a frame larger than the
//! pane's byte cap (`SYNC_OUTPUT_MAX_HELD`, or `GRAPHICS_SYNC_OUTPUT_MAX_HELD`
//! when Kitty graphics are enabled) is released at once. Either way the pane
//! paints again instead of freezing behind a broken program.
use super::*;

/// How long a frame may stay open before its bytes are fed anyway.
/// Ghostty uses 1 s; a real program's frame is a refresh interval
/// (33 ms at 30 fps), so this is ~30 missed frames — long enough that a
/// slow link never splits a frame, short enough that a program which
/// forgets the reset costs one visible second, not a frozen pane.
pub(super) const SYNC_OUTPUT_TIMEOUT: Duration = Duration::from_secs(1);
/// Most bytes a single text-only frame may hold before it is fed regardless.
pub(super) const SYNC_OUTPUT_MAX_HELD: usize = 256 * 1024;
/// Most bytes a graphics-enabled frame may hold so a single inline image
/// transmission inside `?2026h`…`?2026l` lands atomically.
pub(super) const GRAPHICS_SYNC_OUTPUT_MAX_HELD: usize = 16 * 1024 * 1024;

/// Both markers share this prefix; the byte after it is `h` or `l`. A
/// chunk can end with up to the whole prefix and still be mid-marker.
const PREFIX: &[u8] = b"\x1b[?2026";
const BEGIN_MARKER: &[u8] = b"\x1b[?2026h";
/// `ESC [ ? 2026 h` and `ESC [ ? 2026 l`.
const MARKER_LEN: usize = PREFIX.len() + 1;

/// Whether a fed DATA chunk changed visible VT state or remained held
/// offscreen/buffered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FeedOutcome {
    Held,
    Applied,
}

/// The split state: bytes received but not yet fed, and whether a frame
/// is holding them.
#[derive(Default)]
pub(super) struct SyncOutput {
    /// Everything not fed yet: the open frame, plus a trailing partial
    /// marker while no frame is open.
    buffer: Vec<u8>,
    /// Earliest byte index in `buffer` where an unexamined marker may start.
    /// Keeps scanning linear in the bytes received across arbitrarily many
    /// chunks.
    scanned: usize,
    /// A frame is open: `2026h` was fed and `2026l` has not arrived.
    open: bool,
    /// When the open frame began — the timeout's clock.
    since: Option<Instant>,
    #[cfg(test)]
    scanned_bytes: usize,
}

impl SyncOutput {
    /// Appends one DATA chunk; returns the bytes that may be fed now, in
    /// wire order. Empty while a frame is held.
    pub(super) fn push(&mut self, bytes: &[u8], now: Instant, max_held: usize) -> Vec<u8> {
        if bytes.is_empty() {
            if self.open && self.buffer.len() >= max_held {
                return self.flush();
            }
            return Vec::new();
        }
        self.buffer.extend_from_slice(bytes);
        let mut feed_to = 0usize;
        let mut scan = self.scanned;
        #[cfg(test)]
        {
            self.scanned_bytes = self
                .scanned_bytes
                .saturating_add(self.buffer.len().saturating_sub(scan));
        }
        while let Some((at, begin)) = next_marker(&self.buffer, scan) {
            let end = at + MARKER_LEN;
            if begin {
                if !self.open {
                    // Feed the mode set itself: the VT answers DECRQM
                    // from its own state, and `mode(2026)` is true while
                    // the rest of the frame waits here.
                    self.open = true;
                    self.since = Some(now);
                    feed_to = end;
                }
                // A repeated set inside a frame does not restart it.
            } else {
                // The reset ends the frame: everything up to it is fed.
                self.open = false;
                self.since = None;
                feed_to = end;
            }
            scan = end;
        }
        if self.open {
            // Recognize any closing marker above before enforcing the cap.
            if self.buffer.len() - feed_to >= max_held {
                return self.flush();
            }
            let next_scan = scan.max(self.buffer.len().saturating_sub(PREFIX.len()));
            self.scanned = next_scan.saturating_sub(feed_to);
        } else {
            // Nothing is holding the tail: feed it, minus a suffix that
            // may still become a marker in the next chunk.
            let keep = partial_marker_len(&self.buffer[feed_to..]);
            feed_to = self.buffer.len() - keep;
            self.scanned = 0;
        }
        self.take(feed_to)
    }

    /// The instant the hold's bounded wait expires, while one is open.
    pub(super) fn wake(&self) -> Option<Instant> {
        self.since.map(|since| since + SYNC_OUTPUT_TIMEOUT)
    }

    /// Past its bound: the held bytes to feed now, or `None` when the
    /// frame is still inside it.
    pub(super) fn release(&mut self, now: Instant) -> Option<Vec<u8>> {
        let due = self.wake()?;
        (now >= due).then(|| self.flush())
    }

    /// Enforces a smaller byte cap immediately (e.g. when graphics are
    /// disabled while a large synchronized frame is open).
    pub(super) fn enforce_cap(&mut self, max_held: usize) -> Option<Vec<u8>> {
        if self.open && self.buffer.len() >= max_held {
            return Some(self.flush());
        }
        if !self.open && self.buffer.capacity() > max_held {
            self.buffer.shrink_to(self.buffer.len());
        }
        None
    }

    /// A new wire: held bytes belong to the old program and never paint.
    pub(super) fn clear(&mut self) {
        self.buffer = Vec::new();
        self.scanned = 0;
        self.open = false;
        self.since = None;
    }

    /// `true` while a frame is held (tests and diagnostics).
    #[cfg(test)]
    pub(super) fn holding(&self) -> bool {
        self.open
    }

    /// Cumulative bytes scanned across pushes (deterministic linearity test).
    #[cfg(test)]
    pub(super) fn scanned_bytes(&self) -> usize {
        self.scanned_bytes
    }

    fn flush(&mut self) -> Vec<u8> {
        self.open = false;
        self.since = None;
        self.scanned = 0;
        std::mem::take(&mut self.buffer)
    }

    fn take(&mut self, to: usize) -> Vec<u8> {
        if to == 0 {
            return Vec::new();
        }
        if to == self.buffer.len() {
            return std::mem::take(&mut self.buffer);
        }
        let out = self.buffer[..to].to_vec();
        self.buffer.copy_within(to.., 0);
        self.buffer.truncate(self.buffer.len() - to);
        if self.buffer.capacity() > SYNC_OUTPUT_MAX_HELD
            && self.buffer.len() <= SYNC_OUTPUT_MAX_HELD / 4
        {
            self.buffer.shrink_to(self.buffer.len());
        }
        out
    }
}

/// The first `2026h`/`2026l` at or after `from`, as `(offset, begin)`.
fn next_marker(bytes: &[u8], from: usize) -> Option<(usize, bool)> {
    let limit = bytes.len().checked_sub(MARKER_LEN)?;
    let mut at = from;
    while at <= limit {
        let rel = bytes[at..=limit].iter().position(|&b| b == PREFIX[0])?;
        at += rel;
        if &bytes[at..at + PREFIX.len()] == PREFIX {
            match bytes[at + PREFIX.len()] {
                b'h' => return Some((at, true)),
                b'l' => return Some((at, false)),
                _ => {}
            }
        }
        at += 1;
    }
    None
}

/// Length of the longest suffix of `bytes` that is a prefix of a marker —
/// bytes the next chunk may complete. The whole 7-byte prefix counts: a
/// chunk can end exactly there and continue with `h` or `l`.
fn partial_marker_len(bytes: &[u8]) -> usize {
    let max = PREFIX.len().min(bytes.len());
    (1..=max)
        .rev()
        .find(|len| bytes[bytes.len() - len..] == PREFIX[..*len])
        .unwrap_or(0)
}

/// Applies already-released bytes directly to the VT or armed observer
/// repaint (bypassing `SyncOutput` so timed-out bytes cannot re-open a hold).
pub(super) fn apply_ready(live: &mut Live, vt: &mut Option<Vt>, ready: &[u8], now: Instant) {
    if ready.is_empty() {
        return;
    }
    let Some(vt) = vt.as_mut() else {
        return;
    };
    if let Some(repaint) = &mut live.repaint {
        match repaint.feed(vt, ready, now) {
            Ok(repaint::Release::Marker) => live.repaint = None,
            Ok(repaint::Release::Fallback) => {
                live.repaint = None;
                live.paint_fallback = Some(paint_gate::PAINT_FALLBACK_REASON);
            }
            Ok(repaint::Release::Waiting) => {}
            Err(error) => {
                live.repaint = None;
                live.vt_broken = Some(format!("appearance restore: {error}"));
            }
        }
    } else {
        vt.feed(ready);
    }
}

/// Feeds one DATA chunk: a synchronized frame is held back until it
/// closes, so the VT is only ever a complete frame; an armed observer
/// repaint absorbs what it receives and restores appearance at its own
/// marker. Free of `Pane` so the caller can keep its `Live` borrow.
pub(super) fn feed(
    sync: &mut SyncOutput,
    live: &mut Live,
    vt: &mut Option<Vt>,
    bytes: &[u8],
    now: Instant,
    max_held: usize,
) -> FeedOutcome {
    let ready = sync.push(bytes, now, max_held);
    if ready.is_empty() {
        return FeedOutcome::Held;
    }
    apply_ready(live, vt, &ready, now);
    if ready == BEGIN_MARKER {
        FeedOutcome::Held
    } else {
        FeedOutcome::Applied
    }
}

impl Pane {
    /// Maximum bytes `SyncOutput` may buffer for this pane.
    pub(super) fn sync_output_max_held(&self) -> usize {
        if self.kitty_graphics {
            GRAPHICS_SYNC_OUTPUT_MAX_HELD
        } else {
            SYNC_OUTPUT_MAX_HELD
        }
    }

    /// Feeds already-released synchronized bytes directly to the live VT
    /// without passing them back through `SyncOutput`, and drains bells,
    /// clipboard writes, replies, and pending input.
    pub(super) fn apply_released_sync(&mut self, bytes: &[u8], now: Instant) {
        if bytes.is_empty() {
            return;
        }
        let mut replies_to_send = Vec::new();
        let (bells, clipboard) = {
            let State::Live(live) = &mut self.state else {
                return;
            };
            apply_ready(live, &mut self.vt, bytes, now);
            let Some(vt) = self.vt.as_mut() else {
                return;
            };
            let bells = vt.take_bell_count();
            let clipboard = vt.take_clipboard_writes();
            match vt.take_replies() {
                Ok(replies) if !replies.is_empty() => {
                    if live.spec.role == Role::Active {
                        replies_to_send.push(replies);
                    }
                }
                Ok(_) => {}
                Err(error) => live.vt_broken = Some(format!("replies: {error}")),
            }
            (bells, clipboard)
        };
        self.pending_bells = self.pending_bells.saturating_add(bells);
        self.pending_clipboard.extend(clipboard);
        for reply in replies_to_send {
            self.push_reply(reply);
        }
        self.flush_pending();
    }

    /// Feeds a frame whose bounded wait expired. `true` when bytes landed
    /// — the pane must repaint.
    pub(super) fn fire_sync_output(&mut self, now: Instant) -> bool {
        let Some(bytes) = self.sync_output.release(now) else {
            return false;
        };
        if bytes.is_empty() {
            return false;
        }
        self.apply_released_sync(&bytes, now);
        true
    }
}

#[cfg(test)]
#[path = "sync_output_tests.rs"]
mod tests;
