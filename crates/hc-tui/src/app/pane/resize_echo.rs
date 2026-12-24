//! Matches core grid reports against our own resize requests.
//!
//! Without ordered RESIZE on the attach path, the core grid comes from
//! inventory size events, a round trip behind our requests. During a drag,
//! a report can describe an earlier step, so a mismatch only suggests
//! another viewer once every request we sent has come back.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Gives up on echoes that never arrive, such as a request the core
/// applied without reporting a change.
pub(super) const ECHO_BACKSTOP: Duration = Duration::from_secs(1);

/// Bounds the requests remembered during a long drag over a slow link.
/// Dropping the oldest is safe: a later match settles it anyway.
pub(super) const MAX_PENDING: usize = 64;

/// Sizes the core may still report on behalf of our own requests.
#[derive(Debug, Default)]
pub(super) struct ResizeEchoes {
    pending: VecDeque<(u16, u16)>,
    expires: Option<Instant>,
}

impl ResizeEchoes {
    /// Records a grid the core will report: a request we sent, or an
    /// attach reply's grid the inventory has not caught up with. A grid
    /// equal to the last one reported changes nothing, so no report follows.
    pub(super) fn sent(&mut self, size: (u16, u16), core_grid: (u16, u16), now: Instant) {
        let last = self.pending.back().copied().unwrap_or(core_grid);
        if size == last {
            return;
        }
        if self.pending.len() == MAX_PENDING {
            self.pending.pop_front();
        }
        self.pending.push_back(size);
        self.expires = Some(now + ECHO_BACKSTOP);
    }

    /// Applies a core grid report. The core applies requests in order, so
    /// a match also settles every earlier request. The first match wins:
    /// a drag can return to a size it had earlier. Returns `true` when the
    /// report matched one of our pending requests.
    pub(super) fn reported(&mut self, grid: (u16, u16)) -> bool {
        let matched = if let Some(index) = self.pending.iter().position(|size| *size == grid) {
            self.pending.drain(..=index);
            true
        } else {
            false
        };
        if self.pending.is_empty() {
            self.expires = None;
        }
        matched
    }

    /// `true` while a request may still come back.
    pub(super) fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn wake(&self) -> Option<Instant> {
        self.expires
    }

    /// Drops echoes that outlived the backstop: `true` when this changed
    /// whether we are waiting.
    pub(super) fn expire(&mut self, now: Instant) -> bool {
        if self.expires.is_some_and(|at| at <= now) {
            self.pending.clear();
            self.expires = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_that_returns_to_an_earlier_size_waits_for_every_echo() {
        let now = Instant::now();
        let mut echoes = ResizeEchoes::default();
        for cols in [81, 82, 81] {
            echoes.sent((cols, 24), (80, 24), now);
        }
        echoes.reported((81, 24));
        assert!(echoes.waiting(), "the first 81 was the first step");
        echoes.reported((82, 24));
        assert!(echoes.waiting());
        echoes.reported((81, 24));
        assert!(!echoes.waiting());
        assert_eq!(echoes.wake(), None);
    }

    #[test]
    fn a_skipped_report_is_settled_by_a_later_one() {
        let now = Instant::now();
        let mut echoes = ResizeEchoes::default();
        for cols in [81, 82, 83] {
            echoes.sent((cols, 24), (80, 24), now);
        }
        echoes.reported((83, 24));
        assert!(!echoes.waiting());
    }

    #[test]
    fn a_foreign_report_does_not_settle_our_requests() {
        let now = Instant::now();
        let mut echoes = ResizeEchoes::default();
        echoes.sent((81, 24), (80, 24), now);
        echoes.reported((100, 40));
        assert!(echoes.waiting());
    }

    #[test]
    fn requests_that_change_nothing_expect_no_echo() {
        let now = Instant::now();
        let mut echoes = ResizeEchoes::default();
        echoes.sent((80, 24), (80, 24), now);
        assert!(!echoes.waiting());
        echoes.sent((81, 24), (80, 24), now);
        echoes.sent((81, 24), (80, 24), now);
        echoes.reported((81, 24));
        assert!(!echoes.waiting(), "a repeated request expects one echo");
    }

    #[test]
    fn a_long_drag_keeps_only_the_latest_requests() {
        let now = Instant::now();
        let mut echoes = ResizeEchoes::default();
        for cols in 0..MAX_PENDING as u16 + 10 {
            echoes.sent((100 + cols, 24), (80, 24), now);
        }
        assert_eq!(echoes.pending.len(), MAX_PENDING);
        assert_eq!(echoes.pending.front(), Some(&(110, 24)));
        echoes.reported((100 + MAX_PENDING as u16 + 9, 24));
        assert!(!echoes.waiting());
    }

    #[test]
    fn missing_echoes_expire_at_the_backstop() {
        let now = Instant::now();
        let mut echoes = ResizeEchoes::default();
        echoes.sent((81, 24), (80, 24), now);
        let due = echoes.wake().expect("backstop armed");
        assert_eq!(due, now + ECHO_BACKSTOP);
        assert!(!echoes.expire(due - Duration::from_millis(1)));
        assert!(echoes.expire(due));
        assert!(!echoes.waiting());
        assert_eq!(echoes.wake(), None);
    }
}
