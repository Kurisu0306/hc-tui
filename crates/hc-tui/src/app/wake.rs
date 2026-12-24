//! Wake-scoped loop hygiene: which select arm produced the turn, the
//! bounded channel drains that keep one turn from hoarding the loop,
//! and the upkeep each wake source actually needs. The point is that a
//! background DATA burst never pays for input bookkeeping and queued
//! UI events never queue behind a reply storm.
use super::*;
use std::time::Duration;
use tokio::sync::mpsc::error::TryRecvError;

/// Bounded consecutive mouse-motion/wheel batch per loop turn.
const INPUT_BATCH_LIMIT: usize = 32;
const INPUT_BATCH_BUDGET: Duration = Duration::from_millis(1);
/// Bounded pane-event slice granted after sustained mouse bursts so
/// `WriterProgress` and attach `CREDIT` never starve under continuous swipes.
const FAIR_PANE_LIMIT: usize = 8;
const FAIR_PANE_BUDGET: Duration = Duration::from_millis(1);
/// Sustained mouse-turn threshold before forcing a fair pane slice + yield.
const SUSTAINED_MOUSE_TURNS: u8 = 4;

/// Summary of one input turn after optional mouse-burst batching.
pub(super) struct InputBatch {
    pub dirty: bool,
    pub serviced_pane: bool,
    pub yield_after: bool,
}

pub(super) fn is_batchable_mouse(ev: &UiEvent) -> bool {
    matches!(
        ev,
        UiEvent::Mouse(input::MouseInput {
            kind: input::MouseEventKind::Moved
                | input::MouseEventKind::ScrollUp
                | input::MouseEventKind::ScrollDown
                | input::MouseEventKind::ScrollLeft
                | input::MouseEventKind::ScrollRight,
            ..
        })
    )
}

/// Receives the next UI event, giving any boundary event peeked at the end
/// of the previous mouse batch first priority before awaiting `events`.
pub(super) async fn recv_event(
    pending: &mut Option<UiEvent>,
    events: &mut mpsc::Receiver<UiEvent>,
) -> Option<UiEvent> {
    if let Some(ev) = pending.take() {
        return Some(ev);
    }
    events.recv().await
}

/// Which select arm produced this turn — housekeeping scopes itself
/// to the wake's source instead of running every pass per wake.
#[derive(Clone, Copy)]
pub(super) enum WakeKind {
    /// A channel-close wake: the arm disarmed itself, nothing to do.
    None,
    /// A UI event — key, text, paste, resize, focus or mouse.
    Input,
    /// Host-terminal replies, folded as one batch.
    Replies,
    /// A watcher publish or a worker report.
    View,
    /// A `herdr.seen` label-write result.
    Seen,
    /// A sidebar probe result: a Waiting verdict or a workspace branch.
    Waiting,
    /// Attach-actor reports, drained as a bounded batch.
    Pane,
    /// The armed one-shot deadline.
    Deadline,
}

impl WakeKind {
    /// Key-route reconciliation and input rejection: arms that can
    /// change leases or forward input.
    fn routes(self) -> bool {
        matches!(self, Self::Input | Self::View | Self::Pane | Self::Deadline)
    }

    /// Ticking clocks — notices, notifications, selection, copy
    /// feedback and due tab status — run on real time passing, not on
    /// every channel wake.
    fn clocks(self) -> bool {
        matches!(self, Self::Input | Self::View)
    }

    /// Pane bells and clipboard writes drain where their events land.
    fn drains(self) -> bool {
        matches!(self, Self::Pane | Self::Deadline)
    }

    /// The `herdr.seen` label share follows view, input and results.
    fn shares(self) -> bool {
        matches!(self, Self::View | Self::Input | Self::Seen)
    }

    /// The window title tracks what the user can see or drive.
    fn title(self) -> bool {
        matches!(self, Self::View | Self::Input | Self::Pane | Self::Waiting)
    }

    /// Pane targets and observers re-aim only on view or input —
    /// pane/reply/seen/deadline wakes never re-attach.
    fn retargets(self) -> bool {
        matches!(self, Self::Input | Self::View)
    }

    /// Keyboard reporting and pixel-mouse mode sync almost always.
    fn modes(self) -> bool {
        matches!(
            self,
            Self::Input | Self::View | Self::Pane | Self::Replies | Self::Deadline
        )
    }
}

/// `first` plus every reply already queued, folded into one batch —
/// the startup probe storm is ~258 answers and must apply its facts
/// once, not once per reply. Bounded so an endless producer still
/// yields the turn; a disconnect closes the arm for good.
pub(super) fn drain_replies(
    replies: &mut mpsc::Receiver<crate::host::HostReply>,
    first: crate::host::HostReply,
    open: &mut bool,
) -> Vec<crate::host::HostReply> {
    const LIMIT: usize = 512;
    let mut batch = Vec::with_capacity(LIMIT.min(300));
    batch.push(first);
    while batch.len() < LIMIT {
        match replies.try_recv() {
            Ok(reply) => batch.push(reply),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                *open = false;
                break;
            }
        }
    }
    batch
}

impl App {
    /// The earliest armed wake across pane retries, the draw
    /// scheduler and every ticking UI clock.
    pub(super) fn wake_deadline(&self) -> Option<Instant> {
        let due = match (self.pane_wake(), self.sched.deadline()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        due.into_iter()
            .chain(self.notice.as_ref().map(|n| n.deadline))
            .chain(self.notification_deadline())
            .chain(self.next_tab_status)
            .chain(self.agent_age_refresh_at)
            .chain(self.selection_autoscroll_deadline)
            .chain(self.selection_highlight_clear_deadline)
            .chain(self.copy_feedback_deadline)
            .chain(self.waiting_due)
            .chain(self.branch.due)
            .chain(
                self.worktree_remove_wait
                    .as_ref()
                    .and_then(|wait| wait.deadline),
            )
            .chain(self.image_read.as_ref().map(|read| read.deadline))
            .chain(self.install_tick_deadline())
            .chain(self.audio_preview_deadline())
            .min()
    }

    /// True when consecutive mouse motion/wheel events can be dispatched in
    /// one bounded batch without crossing an overlay, drag, or mode boundary.
    fn can_batch_mouse(&self) -> bool {
        self.mode == Mode::Normal
            && !self.quitting
            && self.focused.is_some()
            && self.pane.target() == self.focused.as_deref()
            && self.pane_mouse_gesture.is_none()
            && self.chrome_drag.is_none()
            && self.active_selection_pane().is_none()
            && self.popup.is_none()
            && self.peek.is_none()
            && self.dialog.is_none()
            && self.worktree.is_none()
            && self.global_menu.is_none()
            && self.machines.is_none()
            && self.menu.is_none()
            && !self.help
            && self.file_preview.is_none()
            && self.navigator.is_none()
            && self.update_modal.is_none()
            && self.settings.is_none()
    }

    /// Dispatches `first` and, when it is a stable-pane mouse move/wheel,
    /// drains a bounded burst of consecutive moves/wheels (preserving every
    /// event verbatim and parking any non-batchable boundary event in
    /// `pending`). After sustained bursts, services a bounded slice of
    /// queued pane events so attach/writer work never starves.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn drain_input_batch(
        &mut self,
        first: UiEvent,
        wake: Option<Instant>,
        events: &mut mpsc::Receiver<UiEvent>,
        pending: &mut Option<UiEvent>,
        pane_open: &mut bool,
        consecutive_mouse_turns: &mut u8,
    ) -> InputBatch {
        let batchable = is_batchable_mouse(&first);
        let focused_before = self.focused.clone();
        let start = Instant::now();
        let mut count = 1usize;
        let mut dirty = self.on_input(first, self.area.0);
        let mut hit_budget = false;
        if batchable && self.focused == focused_before && self.can_batch_mouse() {
            while count < INPUT_BATCH_LIMIT {
                if start.elapsed() >= INPUT_BATCH_BUDGET {
                    hit_budget = true;
                    break;
                }
                if wake.is_some_and(|due| Instant::now() >= due) {
                    break;
                }
                match events.try_recv() {
                    Ok(next) => {
                        if !is_batchable_mouse(&next) {
                            *pending = Some(next);
                            break;
                        }
                        dirty |= self.on_input(next, self.area.0);
                        count += 1;
                        if self.focused != focused_before || !self.can_batch_mouse() {
                            break;
                        }
                    }
                    Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                }
            }
        }
        if batchable {
            *consecutive_mouse_turns = consecutive_mouse_turns.saturating_add(1);
        } else {
            *consecutive_mouse_turns = 0;
        }
        let sustained = count >= INPUT_BATCH_LIMIT
            || hit_budget
            || *consecutive_mouse_turns >= SUSTAINED_MOUSE_TURNS;
        let mut serviced_pane = false;
        if sustained {
            *consecutive_mouse_turns = 0;
            if *pane_open {
                let (pane_dirty, drained) = self.drain_pane_events_fair(pane_open);
                dirty |= pane_dirty;
                serviced_pane = drained;
            }
        }
        InputBatch {
            dirty,
            serviced_pane,
            yield_after: sustained,
        }
    }

    /// Services a bounded slice of queued pane events even while more UI
    /// input is waiting — prevents continuous trackpad swipes from starving
    /// `WriterProgress` and outgoing attach credit.
    fn drain_pane_events_fair(&mut self, open: &mut bool) -> (bool, bool) {
        let start = Instant::now();
        let mut dirty = false;
        let mut any = false;
        for _ in 0..FAIR_PANE_LIMIT {
            if any && start.elapsed() >= FAIR_PANE_BUDGET {
                break;
            }
            match self.pane_rx.try_recv() {
                Ok(ev) => {
                    dirty |= self.pane_event(ev, Instant::now());
                    any = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    *open = false;
                    break;
                }
            }
        }
        (dirty, any)
    }

    /// `first` plus a shallow drain of queued attach reports: a DATA
    /// flood stops early for a queued UI event (unless input is the one
    /// yielding this turn) or a passed deadline and re-races the arms
    /// next turn.
    pub(super) fn drain_pane_events(
        &mut self,
        first: PaneEv,
        wake: Option<Instant>,
        events: &mpsc::Receiver<UiEvent>,
        pending: &Option<UiEvent>,
        yield_to_input: bool,
        open: &mut bool,
    ) -> bool {
        const LIMIT: usize = 16;
        let mut dirty = self.pane_event(first, Instant::now());
        for _ in 1..LIMIT {
            if (yield_to_input && (pending.is_some() || !events.is_empty()))
                || wake.is_some_and(|due| Instant::now() >= due)
            {
                break;
            }
            match self.pane_rx.try_recv() {
                Ok(ev) => dirty |= self.pane_event(ev, Instant::now()),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    *open = false;
                    break;
                }
            }
        }
        dirty
    }

    /// Post-turn upkeep, scoped to the wake's source: only the arms
    /// that can move its state run its clocks, drains and syncs. A
    /// deadline that already passed during the turn is owed its work
    /// here rather than re-arming the select. `arm_dirty` carries the
    /// select arm's own report — one `mark_dirty` covers both.
    pub(super) fn housekeeping(
        &mut self,
        kind: WakeKind,
        wake: Option<Instant>,
        arm_dirty: bool,
        serviced_pane: bool,
    ) {
        let now = Instant::now();
        let mut dirty = arm_dirty;
        let deadline_due = matches!(kind, WakeKind::Deadline) || wake.is_some_and(|due| now >= due);
        // Anti-starvation: a wake that queued after the pane retry's
        // deadline still owes the due retry now.
        if !matches!(kind, WakeKind::Deadline)
            && deadline_due
            && self.pane_wake().is_some_and(|due| now >= due)
        {
            dirty |= self.pane_retry(now);
        }
        // The image-read hold bound is owed on any wake that lands at
        // or past it, not only the deadline arm itself.
        if deadline_due {
            dirty |= self.expire_image_read(now);
            dirty |= self.tick_audio_preview(now);
        }
        if kind.routes() {
            self.reconcile_key_routes();
            if let Some(reason) = self.pane.take_input_rejection() {
                self.reject_input(&reason);
            }
        }
        if deadline_due || kind.clocks() {
            dirty |= self.expire_notice(now);
            dirty |= self.tick_notifications(now);
            dirty |= self.tick_selection(now) | self.tick_copy_feedback(now);
            if self.next_tab_status.is_some_and(|due| now >= due) {
                dirty |= self.update_tab_status(now);
            }
            // Ages count whole minutes; the frame this asks for re-arms
            // the deadline while any is still drawn.
            if self.agent_age_refresh_at.is_some_and(|due| now >= due) {
                self.agent_age_refresh_at = None;
                dirty = true;
            }
        }
        // The armed re-probe cadence fires through the same deadline;
        // publish-driven ticks already ran inside `on_view`.
        if deadline_due {
            self.tick_waiting(now);
            self.tick_branch(now);
            self.tick_worktree_remove(now);
        }
        if kind.drains() || serviced_pane {
            self.drain_bells();
            dirty |= self.drain_clipboard_writes();
        }
        if kind.shares() {
            self.share_seen();
        }
        if kind.title() {
            self.update_window_title();
        }
        if dirty {
            self.sched.mark_dirty(now);
        }
    }

    /// Wire-side sync after `maybe_draw`: pane re-aiming only happens
    /// on input/view turns (or the first pass that seeds the pre-loop
    /// `on_view`), never on pane/reply/seen/deadline wakes; keyboard
    /// and pixel-mouse modes track everything but idle/seen wakes.
    pub(super) fn post_draw_sync(&mut self, kind: WakeKind, need_pane_sync: &mut bool) {
        if *need_pane_sync || kind.retargets() {
            self.sync_target();
            self.sync_observers();
            *need_pane_sync = false;
        }
        if kind.modes() {
            self.sync_keyboard_report_all();
            self.sync_pixel_mouse();
        }
    }
}
