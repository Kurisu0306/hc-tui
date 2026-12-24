//! Atomic initial-paint staging: holds a cold attach's replacement VT
//! offscreen and buffers a core-prefixed warm screen repaint until the
//! `?9001h/l` barrier (or bounded fallback) lands.
//!
//! Without staging, a multi-chunk `Terminal::paint` with thousands of
//! scrollback lines streams every historical screen through the visible VT
//! (wiping any retained screen on chunk 1) before erasing and painting the
//! live screen, and a split warm `paint(0)` flashes blank between `\x1b[2J`
//! and the replacement cells.
use super::*;

/// Cold-attach offscreen VT and host color baseline.
pub(super) struct ColdStaging {
    pub vt: Vt,
    pub initial: Option<hc_vt::Colors>,
}

/// Offscreen initial-paint buffer owned by `Live` while `paint_gate` is shut.
pub(super) enum Staging {
    /// Cold attach: builds the fresh VT offscreen so neither a missing
    /// surface nor a retained reconnect screen shows half-replayed history.
    Cold(Box<ColdStaging>),
    /// Warm attach (`history == 0`): buffers a core-prefixed screen repaint
    /// (`\x18\x1b[!p...`) until `?9001h/l` or fallback so a split erase +
    /// cells sequence lands in one shot. Non-core streams drop out on the
    /// first mismatching byte and feed the continued VT directly.
    Warm {
        bytes: Vec<u8>,
        matching: Option<usize>,
    },
}

/// Result of advancing `Staging::Warm`'s prefix matcher over a chunk.
enum PrefixStep {
    /// Still matching or confirmed `CORE_PAINT_PREFIX`.
    Keep(Option<usize>),
    /// Diverged from `CORE_PAINT_PREFIX`: flush directly to the live VT.
    Mismatch,
}

fn step_core_prefix(matching: Option<usize>, bytes: &[u8]) -> PrefixStep {
    let Some(mut matched) = matching else {
        return PrefixStep::Keep(None);
    };
    for &byte in bytes {
        if byte == paint_gate::CORE_PAINT_PREFIX[matched] {
            matched += 1;
            if matched == paint_gate::CORE_PAINT_PREFIX.len() {
                return PrefixStep::Keep(None);
            }
        } else {
            return PrefixStep::Mismatch;
        }
    }
    PrefixStep::Keep(Some(matched))
}

impl Pane {
    /// `true` when the live wire has a VT diagnostic worth surfacing.
    pub(crate) fn has_vt_error(&self) -> bool {
        matches!(&self.state, State::Live(live) if live.vt_broken.is_some())
    }

    /// Handles one `Output::Data` chunk on the live attach. Returns whether
    /// any bytes reached the visible VT (`Applied`) or remained held in
    /// staging / synchronized output (`Held`).
    pub(super) fn on_data(&mut self, bytes: &[u8], now: Instant) -> sync_output::FeedOutcome {
        let Some(role) = (match &self.state {
            State::Live(live) => Some(live.spec.role),
            _ => None,
        }) else {
            return sync_output::FeedOutcome::Held;
        };
        // Defensive: attach_task consumes size-holder DATA at the wire and
        // never forwards it — a stray chunk still returns its credit here
        // so nothing can stall the stream.
        if role == Role::SizeLease {
            if let State::Live(live) = &mut self.state
                && let Err(error) = live.attach.consume(bytes.len())
            {
                live.vt_broken = Some(format!("credit: {error}"));
            }
            return sync_output::FeedOutcome::Held;
        }
        self.begin_paint_if_needed();
        let awaiting = matches!(&self.state, State::Live(live) if live.paint_gate.await_paint());
        let outcome = if awaiting {
            self.on_initial_paint_data(bytes, now)
        } else {
            self.feed_live_data(bytes, now)
        };
        if let State::Live(live) = &mut self.state
            && let Err(error) = live.attach.consume(bytes.len())
        {
            live.vt_broken = Some(format!("credit: {error}"));
        }
        // Fresh VT built (or live bytes landed): input queued for this
        // incarnation encodes once, under the fresh post-paint modes.
        self.flush_pending();
        outcome
    }

    /// Initializes cold or warm staging on the attach's first DATA chunk.
    fn begin_paint_if_needed(&mut self) {
        let State::Live(live) = &mut self.state else {
            return;
        };
        if live.paint_started {
            return;
        }
        live.paint_started = true;
        // A warm attach continues the VT its predecessor was feeding: the
        // screen-only paint lands in it and scrollback survives the switch.
        // Anything else builds a fresh VT offscreen at the reply's grid.
        let warm = self.await_warm && self.vt.is_some();
        self.await_warm = false;
        self.warm_expect = None;
        if warm {
            live.staging = Some(Staging::Warm {
                bytes: Vec::new(),
                matching: Some(0),
            });
        } else {
            let mut vt = Vt::new(live.core_grid.0, live.core_grid.1, self.scrollback_bytes);
            if self.kitty_graphics
                && let Err(error) = vt.enable_kitty_graphics()
            {
                live.vt_broken = Some(format!("kitty graphics: {error}"));
            }
            let initial = events::seed_host(&mut vt, &self.host);
            live.staging = Some(Staging::Cold(Box::new(ColdStaging { vt, initial })));
        }
    }

    /// Feeds one DATA chunk while `paint_gate` is shut, promoting staging
    /// atomically on `?9001h/l` or bounded fallback and forwarding any
    /// post-marker live tail through `SyncOutput`.
    fn on_initial_paint_data(&mut self, bytes: &[u8], now: Instant) -> sync_output::FeedOutcome {
        let released = {
            let State::Live(live) = &mut self.state else {
                return sync_output::FeedOutcome::Held;
            };
            live.paint_gate.feed(bytes, now)
        };
        let (paint_bytes, live_tail) = match released {
            Some(paint_gate::GateEnd::Marker(at)) => (&bytes[..at], &bytes[at..]),
            Some(paint_gate::GateEnd::Fallback) | None => (bytes, &[][..]),
        };
        let mut outcome = self.feed_paint_bytes(paint_bytes, now);
        if let Some(end) = released {
            self.promote_staging(matches!(end, paint_gate::GateEnd::Fallback));
            outcome = sync_output::FeedOutcome::Applied;
            if !live_tail.is_empty() {
                let _ = self.feed_live_data(live_tail, now);
            }
        }
        outcome
    }

    /// Absorbs initial-paint bytes into cold/warm staging (or directly into
    /// the warm VT once a non-core stream diverges from `\x18\x1b[!p`).
    fn feed_paint_bytes(&mut self, paint_bytes: &[u8], now: Instant) -> sync_output::FeedOutcome {
        let max_held = self.sync_output_max_held();
        let mut replies_to_send = Vec::new();
        let mut bells = 0u64;
        let mut direct_warm: Option<Vec<u8>> = None;
        let mut outcome = sync_output::FeedOutcome::Held;
        let active_role;
        {
            let State::Live(live) = &mut self.state else {
                return sync_output::FeedOutcome::Held;
            };
            active_role = live.spec.role == Role::Active;
            match live.staging.as_mut() {
                Some(Staging::Cold(cold)) => {
                    cold.vt.feed(paint_bytes);
                    drain_paint_vt(
                        &mut cold.vt,
                        active_role,
                        &mut bells,
                        &mut replies_to_send,
                        &mut live.vt_broken,
                    );
                }
                Some(Staging::Warm { bytes, matching }) => {
                    match step_core_prefix(*matching, paint_bytes) {
                        PrefixStep::Keep(next) => {
                            *matching = next;
                            bytes.extend_from_slice(paint_bytes);
                        }
                        PrefixStep::Mismatch => {
                            if let Some(Staging::Warm { mut bytes, .. }) = live.staging.take() {
                                bytes.extend_from_slice(paint_bytes);
                                direct_warm = Some(bytes);
                            }
                        }
                    }
                }
                None => {
                    // Already dropped out of warm staging on an earlier chunk.
                    outcome = sync_output::feed(
                        &mut self.sync_output,
                        live,
                        &mut self.vt,
                        paint_bytes,
                        now,
                        max_held,
                    );
                    if let Some(vt) = self.vt.as_mut() {
                        drain_paint_vt(
                            vt,
                            active_role,
                            &mut bells,
                            &mut replies_to_send,
                            &mut live.vt_broken,
                        );
                    }
                }
            }
        }
        if let Some(bytes) = direct_warm {
            self.render_cache = None;
            self.vt_current = true;
            if let State::Live(live) = &mut self.state {
                resize_to_core_grid(&mut self.vt, live);
                outcome = sync_output::feed(
                    &mut self.sync_output,
                    live,
                    &mut self.vt,
                    &bytes,
                    now,
                    max_held,
                );
                if let Some(vt) = self.vt.as_mut() {
                    drain_paint_vt(
                        vt,
                        active_role,
                        &mut bells,
                        &mut replies_to_send,
                        &mut live.vt_broken,
                    );
                }
            }
        }
        self.pending_bells = self.pending_bells.saturating_add(bells);
        for reply in replies_to_send {
            self.push_reply(reply);
        }
        outcome
    }

    /// Atomically commits staged initial paint to `self.vt` when the paint
    /// gate releases (at `?9001h/l`, byte cap, or timer fallback).
    pub(super) fn promote_staging(&mut self, fallback: bool) {
        let mut replies_to_send = Vec::new();
        let mut bells = 0u64;
        {
            let State::Live(live) = &mut self.state else {
                return;
            };
            if fallback {
                live.paint_fallback = Some(paint_gate::PAINT_FALLBACK_REASON);
            }
            let active_role = live.spec.role == Role::Active;
            match live.staging.take() {
                Some(Staging::Cold(cold)) => {
                    let ColdStaging {
                        mut vt, initial, ..
                    } = *cold;
                    if vt.size() != Ok(live.core_grid)
                        && let Err(error) = vt.resize(live.core_grid.0, live.core_grid.1)
                    {
                        live.vt_broken = Some(format!("resize: {error}"));
                    }
                    drain_paint_vt(
                        &mut vt,
                        active_role,
                        &mut bells,
                        &mut replies_to_send,
                        &mut live.vt_broken,
                    );
                    self.initial = initial;
                    self.render_cache = None;
                    self.vt = Some(vt);
                    self.vt_current = true;
                }
                Some(Staging::Warm { bytes, .. }) => {
                    self.render_cache = None;
                    self.vt_current = true;
                    resize_to_core_grid(&mut self.vt, live);
                    if let Some(vt) = self.vt.as_mut() {
                        // The replay carries no pixels: erase around the
                        // images the program is still showing.
                        warm_images::feed_keeping_images(vt, &bytes);
                        drain_paint_vt(
                            vt,
                            active_role,
                            &mut bells,
                            &mut replies_to_send,
                            &mut live.vt_broken,
                        );
                    }
                }
                None => {
                    resize_to_core_grid(&mut self.vt, live);
                }
            }
        }
        self.pending_bells = self.pending_bells.saturating_add(bells);
        for reply in replies_to_send {
            self.push_reply(reply);
        }
    }

    /// Feeds post-paint live program bytes through `SyncOutput` into `self.vt`.
    fn feed_live_data(&mut self, bytes: &[u8], now: Instant) -> sync_output::FeedOutcome {
        let max_held = self.sync_output_max_held();
        let mut replies_to_send = Vec::new();
        let (outcome, bells, clipboard) = {
            let State::Live(live) = &mut self.state else {
                return sync_output::FeedOutcome::Held;
            };
            let outcome = sync_output::feed(
                &mut self.sync_output,
                live,
                &mut self.vt,
                bytes,
                now,
                max_held,
            );
            if outcome == sync_output::FeedOutcome::Held {
                return outcome;
            }
            let Some(vt) = self.vt.as_mut() else {
                return outcome;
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
            (outcome, bells, clipboard)
        };
        self.pending_bells = self.pending_bells.saturating_add(bells);
        self.pending_clipboard.extend(clipboard);
        for reply in replies_to_send {
            self.push_reply(reply);
        }
        outcome
    }
}

fn resize_to_core_grid(vt: &mut Option<Vt>, live: &mut Live) {
    if let Some(vt) = vt.as_mut()
        && vt.size() != Ok(live.core_grid)
        && let Err(error) = vt.resize(live.core_grid.0, live.core_grid.1)
    {
        live.vt_broken = Some(format!("resize: {error}"));
    }
}

/// Drains bells, automatic replies and paint-era clipboard writes (which
/// are always discarded — only live output counts as a program copy).
fn drain_paint_vt(
    vt: &mut Vt,
    active_role: bool,
    bells: &mut u64,
    replies_to_send: &mut Vec<Vec<u8>>,
    vt_broken: &mut Option<String>,
) {
    *bells = bells.saturating_add(vt.take_bell_count());
    let _ = vt.take_clipboard_writes();
    match vt.take_replies() {
        Ok(replies) if !replies.is_empty() => {
            if active_role {
                replies_to_send.push(replies);
            }
        }
        Ok(_) => {}
        Err(error) => *vt_broken = Some(format!("replies: {error}")),
    }
}
