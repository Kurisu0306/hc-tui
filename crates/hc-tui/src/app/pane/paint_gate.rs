//! The `?9001h/l` gate's bounded wait. The marker stays the primary
//! release for initial paint and observer repaints, but a core that
//! omits it must not pin queued input, the retained screen or the
//! core-grid size forever: once DATA is flowing, the deadline or the
//! byte cap releases the gate as a fallback.
//!
//! A cold `herdr-core` `Terminal::paint` with scrollback (`history > 0`,
//! beginning with `\x18\x1b[!p`) routinely exceeds 256 KiB and spans many
//! wire chunks over a remote link. Recognizing its header lets the gate
//! hold through a full styled history replay — refreshing a wider inter-chunk
//! idle clock as chunks arrive up to a hard ceiling — while keeping the
//! tighter 256 KiB / 200 ms fallback for screen-only paints and non-core
//! streams.
use super::*;

/// Longest idle gap the gate waits once DATA is flowing — an idle shell's
/// single prompt chunk must still release human input.
pub(super) const PAINT_FALLBACK_DELAY: Duration = Duration::from_millis(200);
/// Longest idle gap between chunks of a confirmed `herdr-core` cold history
/// replay (`\x18\x1b[!p`, `history > 0`). Remote SSH/Wi-Fi jitter can pause
/// past 200 ms mid-replay; waiting longer prevents promoting half-replayed
/// history onto the visible screen while `COLD_HISTORY_MAX_DELAY` still
/// bounds total wait.
pub(super) const COLD_HISTORY_IDLE_DELAY: Duration = Duration::from_millis(1500);
/// Hard total wait ceiling for an actively streaming core history replay.
pub(super) const COLD_HISTORY_MAX_DELAY: Duration = Duration::from_secs(5);
/// Default DATA cap before releasing without `?9001` (screen-only paints
/// and streams without a core `Terminal::paint` header).
pub(super) const PAINT_FALLBACK_MAX_BYTES: usize = 256 * 1024;
/// Minimum byte budget for a cold core history replay (`history > 0`,
/// leading `\x18\x1b[!p`), wide enough for thousands of styled lines.
pub(super) const COLD_HISTORY_MIN_BYTES: usize = 4 * 1024 * 1024;
/// Upper bound on the cold core history gate so a broken stream still
/// releases even with a huge scrollback budget.
pub(super) const COLD_HISTORY_MAX_BYTES: usize = 32 * 1024 * 1024;
/// Every `herdr-core` `Terminal::paint` starts with CAN (`0x18`) + DECSTR.
pub(super) const CORE_PAINT_PREFIX: &[u8] = b"\x18\x1b[!p";
/// Surfaced on the status line when a paint wait released without `?9001`.
pub(super) const PAINT_FALLBACK_REASON: &str = "paint marker omitted";

/// How a paint wait released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GateEnd {
    /// `?9001h/l` arrived — the normal release, with the byte offset in
    /// the current chunk immediately after the 8-byte marker.
    Marker(usize),
    /// The byte cap or the deadline released the gate without a marker.
    Fallback,
}

/// Leading-prefix state for distinguishing a genuine `herdr-core`
/// `Terminal::paint` stream (`\x18\x1b[!p`) from raw/legacy streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrefixState {
    Matching(usize),
    CorePaint,
    Other,
}

impl PrefixState {
    fn observe(&mut self, bytes: &[u8]) {
        let PrefixState::Matching(mut matched) = *self else {
            return;
        };
        for &byte in bytes {
            if byte == CORE_PAINT_PREFIX[matched] {
                matched += 1;
                if matched == CORE_PAINT_PREFIX.len() {
                    *self = PrefixState::CorePaint;
                    return;
                }
            } else {
                *self = PrefixState::Other;
                return;
            }
        }
        *self = PrefixState::Matching(matched);
    }
}

/// Initial-paint gate progress: the split-marker tail plus fallback
/// state. `await_paint` lives here so every consumer reads one truth.
pub(super) struct PaintGate {
    /// No `?9001` and no fallback yet: input waits, screen retained.
    await_paint: bool,
    /// Up to 7 trailing bytes, bridging a marker split across chunks.
    tail: Vec<u8>,
    /// When the first DATA chunk arrived — bounds total streaming wait.
    started_at: Option<Instant>,
    /// Armed on the first DATA chunk — never at attach open, so a slow
    /// link cannot time the gate out before history starts arriving.
    deadline: Option<Instant>,
    /// DATA bytes scanned while waiting — the byte-cap half.
    bytes: usize,
    /// Whether this attach asked the core for scrollback history.
    history_requested: bool,
    /// Byte cap used once `CORE_PAINT_PREFIX` confirms a cold core replay.
    cold_max_bytes: usize,
    /// Prefix matcher for `CORE_PAINT_PREFIX`.
    prefix: PrefixState,
}

fn find_marker(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(8)
        .position(|part| part == b"\x1b[?9001h" || part == b"\x1b[?9001l")
        .map(|at| at + 8)
}

impl PaintGate {
    pub(super) fn new(requested_history: u64, scrollback_bytes: usize) -> Self {
        Self {
            await_paint: true,
            tail: Vec::new(),
            started_at: None,
            deadline: None,
            bytes: 0,
            history_requested: requested_history > 0,
            cold_max_bytes: scrollback_bytes
                .saturating_mul(2)
                .clamp(COLD_HISTORY_MIN_BYTES, COLD_HISTORY_MAX_BYTES),
            prefix: PrefixState::Matching(0),
        }
    }

    /// The retained-screen/input gate is still shut.
    pub(super) fn await_paint(&self) -> bool {
        self.await_paint
    }

    /// The armed fallback deadline while the gate is shut.
    pub(super) fn wake(&self) -> Option<Instant> {
        if self.await_paint {
            self.deadline
        } else {
            None
        }
    }

    fn is_core_history(&self) -> bool {
        self.history_requested && self.prefix == PrefixState::CorePaint
    }

    fn max_bytes(&self) -> usize {
        if self.is_core_history() {
            self.cold_max_bytes
        } else {
            PAINT_FALLBACK_MAX_BYTES
        }
    }

    /// One DATA chunk while the gate is shut: the marker releases
    /// normally with its post-marker split offset; otherwise bytes
    /// accumulate, the clock arms (or refreshes for an actively streaming
    /// core history replay up to the hard ceiling), and either bound
    /// releases the gate via the bounded fallback.
    pub(super) fn feed(&mut self, bytes: &[u8], now: Instant) -> Option<GateEnd> {
        if !self.await_paint {
            return None;
        }
        self.prefix.observe(bytes);
        let old = self.tail.len();
        let prefix = bytes.len().min(7);
        let mut bridge = std::mem::take(&mut self.tail);
        bridge.extend_from_slice(&bytes[..prefix]);
        if let Some(end) = find_marker(&bridge) {
            self.await_paint = false;
            return Some(GateEnd::Marker(end - old));
        }
        if let Some(end) = find_marker(bytes) {
            self.await_paint = false;
            return Some(GateEnd::Marker(end));
        }
        if bytes.len() >= 7 {
            self.tail.extend_from_slice(&bytes[bytes.len() - 7..]);
        } else {
            let keep = bridge.len().saturating_sub(7);
            self.tail.extend_from_slice(&bridge[keep..]);
        }
        self.bytes = self.bytes.saturating_add(bytes.len());
        if self.bytes >= self.max_bytes() || self.deadline.is_some_and(|d| now >= d) {
            self.await_paint = false;
            self.tail.clear();
            return Some(GateEnd::Fallback);
        }
        let started = *self.started_at.get_or_insert(now);
        if self.is_core_history() {
            let cap = started + COLD_HISTORY_MAX_DELAY;
            self.deadline = Some((now + COLD_HISTORY_IDLE_DELAY).min(cap));
        } else {
            self.deadline.get_or_insert(now + PAINT_FALLBACK_DELAY);
        }
        None
    }

    /// The timer half: releases the shut gate past its armed deadline.
    pub(super) fn fire(&mut self, now: Instant) -> bool {
        if self.await_paint && self.deadline.is_some_and(|d| now >= d) {
            self.await_paint = false;
            self.tail.clear();
            true
        } else {
            false
        }
    }
}

impl Pane {
    /// Releases the live wire's paint waits whose deadlines passed —
    /// the initial gate and an observer repaint. Queued input then
    /// encodes under the VT as it stands: a missing marker must never
    /// pin human input forever.
    pub(super) fn fire_paint_fallback(&mut self, now: Instant) -> bool {
        let gate_fired = if let State::Live(live) = &mut self.state {
            live.paint_gate.fire(now)
        } else {
            false
        };
        if gate_fired {
            self.promote_staging(true);
        }
        let repaint_fired = {
            let State::Live(live) = &mut self.state else {
                return gate_fired;
            };
            if live
                .repaint
                .as_ref()
                .is_some_and(|repaint| now >= repaint.deadline())
                && let Some(mut repaint) = live.repaint.take()
            {
                if let Some(vt) = &mut self.vt {
                    repaint.finish_without_marker(vt);
                }
                live.paint_fallback = Some(PAINT_FALLBACK_REASON);
                true
            } else {
                false
            }
        };
        let released = gate_fired || repaint_fired;
        if released {
            self.flush_pending();
            self.sync_pacing();
        }
        released
    }
}
