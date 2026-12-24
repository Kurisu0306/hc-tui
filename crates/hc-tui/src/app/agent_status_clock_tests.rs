use std::collections::HashMap;
use std::time::{Duration, Instant};

use hc_proto::watch::View;

use super::tests::endpoint_of;
use super::{AgentStatusClock, hydrate_instant};
use crate::chrome::sidebar_compact::agent_elapsed_age;
use crate::chrome::snapshot::{ClientEndpointId, ClientShellEndpoint};
use crate::chrome::status::AgentStatus::{self, Blocked, Done, Idle, Unknown, Working};

const SYS: u64 = 1_700_000_000_000;

fn view_with_core(id: &str) -> View {
    View {
        generation: 1,
        core: Some(hc_proto::hello::CoreInfo {
            id: id.into(),
            name: id.into(),
            hostname: None,
        }),
        ..Default::default()
    }
}

struct Harness {
    clock: AgentStatusClock,
    base: Instant,
}

impl Harness {
    fn new() -> Self {
        Self {
            clock: AgentStatusClock::default(),
            base: Instant::now() + Duration::from_secs(600),
        }
    }

    fn at(&self, dt_s: u64) -> Instant {
        self.base + Duration::from_secs(dt_s)
    }

    fn ago(&self, dt_s: u64, age_s: u64) -> Instant {
        self.at(dt_s) - Duration::from_secs(age_s)
    }

    fn sync_core(&mut self, core: &str, eps: &[ClientShellEndpoint], dt_s: u64, sys: u64) {
        self.clock
            .sync_at(&view_with_core(core), eps, self.at(dt_s), sys);
    }

    fn sync(&mut self, items: &[(&str, AgentStatus, Option<u64>)], dt_s: u64, sys: u64) {
        self.sync_core(
            "core-1",
            &[endpoint_of(ClientEndpointId::Local, items)],
            dt_s,
            sys,
        );
    }

    fn assert_ep(
        &self,
        ep: &ClientEndpointId,
        pane: &str,
        st: AgentStatus,
        since: Option<Instant>,
    ) {
        assert_eq!(self.clock.status_since(ep, pane), Some((st, since)));
        let key = (ep.clone(), pane.to_owned());
        assert_eq!(self.clock.since_map().get(&key).copied(), since);
    }

    fn assert_loc(&self, pane: &str, st: AgentStatus, since: Option<Instant>) {
        self.assert_ep(&ClientEndpointId::Local, pane, st, since);
    }
}

#[test]
fn cold_attach_hydrates_non_unknown_status_from_status_ms() {
    let mut h = Harness::new();
    h.sync(&[("p1", Working, Some(SYS - 120_000))], 0, SYS);
    h.assert_loc("p1", Working, Some(h.ago(0, 120)));
    assert_eq!(
        agent_elapsed_age(
            h.clock.compact_context(true, h.at(0)),
            &ClientEndpointId::Local,
            "p1"
        )
        .as_deref(),
        Some("2m")
    );
}

#[test]
fn unknown_status_omits_age_on_cold_attach_and_clears_on_transition() {
    let mut h = Harness::new();
    h.sync(
        &[
            ("p1", Unknown, Some(SYS - 60_000)),
            ("p2", Working, Some(SYS - 60_000)),
        ],
        0,
        SYS,
    );
    h.assert_loc("p1", Unknown, None);
    h.assert_loc("p2", Working, Some(h.ago(0, 60)));

    h.sync(
        &[
            ("p1", Unknown, Some(SYS - 60_000)),
            ("p2", Unknown, Some(SYS + 1_000)),
        ],
        10,
        SYS + 10_000,
    );
    h.assert_loc("p2", Unknown, None);
}

#[test]
fn cold_attach_without_status_ms_stays_none_until_observed_transition() {
    let mut h = Harness::new();
    h.sync(&[("p1", Idle, None)], 0, SYS);
    h.assert_loc("p1", Idle, None);

    h.sync(&[("p1", Working, None)], 30, SYS + 30_000);
    h.assert_loc("p1", Working, Some(h.at(30)));
}

#[test]
fn unchanged_status_and_status_ms_preserves_instant_across_ntp_jumps() {
    let mut h = Harness::new();
    let (ms, expected) = (Some(SYS - 60_000), Some(h.ago(0, 60)));
    h.sync(&[("p1", Working, ms)], 0, SYS);
    h.assert_loc("p1", Working, expected);

    h.sync(&[("p1", Working, ms)], 10, SYS + 3_600_000);
    h.assert_loc("p1", Working, expected);

    h.sync(&[("p1", Working, ms)], 20, SYS - 3_600_000);
    h.assert_loc("p1", Working, expected);
}

#[test]
fn observed_transition_with_unchanged_status_ms_stamps_monotonic_now() {
    let mut h = Harness::new();
    let ms = Some(SYS - 300_000);
    h.sync(&[("p1", Done, ms)], 0, SYS);
    h.sync(&[("p1", Idle, ms)], 15, SYS + 15_000);
    h.assert_loc("p1", Idle, Some(h.at(15)));
}

#[test]
fn observed_transition_with_fresh_status_ms_hydrates_or_falls_back_on_excess_skew() {
    let mut h = Harness::new();
    h.sync(&[("p1", Working, Some(SYS - 120_000))], 0, SYS);

    h.sync(&[("p1", Done, Some(SYS + 15_000))], 20, SYS + 20_000);
    h.assert_loc("p1", Done, Some(h.ago(20, 5)));

    h.sync(&[("p1", Blocked, Some(SYS + 90_001))], 30, SYS + 30_000);
    h.assert_loc("p1", Blocked, Some(h.at(30)));
}

#[test]
fn unchanged_status_rehydrates_on_late_or_fresh_status_ms_and_clears_excess_skew() {
    let mut h = Harness::new();
    h.sync(&[("p1", Working, None)], 0, SYS);
    h.assert_loc("p1", Working, None);

    h.sync(&[("p1", Working, Some(SYS - 35_000))], 10, SYS + 10_000);
    h.assert_loc("p1", Working, Some(h.ago(10, 45)));

    h.sync(&[("p1", Working, Some(SYS + 18_000))], 20, SYS + 20_000);
    h.assert_loc("p1", Working, Some(h.ago(20, 2)));

    h.sync(&[("p1", Working, Some(SYS + 90_001))], 30, SYS + 30_000);
    h.assert_loc("p1", Working, None);
}

#[test]
fn unchanged_status_clearing_status_ms_preserves_since_and_rehydrates_later() {
    let mut h = Harness::new();
    let ms = SYS - 90_000;
    h.sync(&[("p1", Blocked, Some(ms))], 0, SYS);
    let initial = Some(h.ago(0, 90));
    h.assert_loc("p1", Blocked, initial);

    h.sync(&[("p1", Blocked, None)], 15, SYS + 15_000);
    h.assert_loc("p1", Blocked, initial);

    h.sync(&[("p1", Blocked, Some(ms))], 30, SYS + 30_000);
    h.assert_loc("p1", Blocked, Some(h.ago(30, 120)));
}

#[test]
fn forward_skew_boundary_clamps_within_60s_and_omits_past_60s() {
    let mut h = Harness::new();
    h.sync(
        &[
            ("p_clamp", Working, Some(SYS + 60_000)),
            ("p_omit", Working, Some(SYS + 60_001)),
        ],
        0,
        SYS,
    );
    h.assert_loc("p_clamp", Working, Some(h.at(0)));
    h.assert_loc("p_omit", Working, None);
}

#[test]
fn monotonic_uptime_underflow_returns_none_without_panicking() {
    let mut h = Harness::new();
    // Signed `i64` `Timespec` on 64-bit Linux returns `Some` with negative `tv_sec`; unsigned-`Instant`
    // macOS/Windows targets return `None` (matches `sidebar_compact_tests.rs:189-197`).
    let expected = h.at(0).checked_sub(Duration::from_millis(u64::MAX));
    assert_eq!(hydrate_instant(h.at(0), u64::MAX, Some(0)), expected);

    h.sync(&[("p1", Working, Some(0))], 0, u64::MAX);
    h.assert_loc("p1", Working, expected);
    assert_eq!(
        agent_elapsed_age(
            h.clock.compact_context(true, h.at(0)),
            &ClientEndpointId::Local,
            "p1",
        )
        .is_some(),
        expected.is_some()
    );
}

#[test]
fn core_reconnect_resets_and_rehydrates_from_new_core() {
    let mut h = Harness::new();
    h.sync(
        &[
            ("p1", Working, Some(SYS - 120_000)),
            ("p2", Idle, Some(SYS - 30_000)),
        ],
        0,
        SYS,
    );
    let ep2 = endpoint_of(
        ClientEndpointId::Local,
        &[("p1", Working, Some(SYS + 45_000)), ("p2", Idle, None)],
    );
    h.sync_core("core-2", &[ep2], 60, SYS + 60_000);
    assert_eq!(h.clock.len(), 2);
    assert_eq!(h.clock.since_map().len(), 1);
    h.assert_loc("p1", Working, Some(h.ago(60, 15)));
    h.assert_loc("p2", Idle, None);
}

#[test]
fn compact_context_disabled_returns_empty_even_with_hydrated_entries() {
    let mut h = Harness::new();
    h.sync(&[("p1", Working, Some(SYS - 60_000))], 0, SYS);

    let disabled = h.clock.compact_context(false, h.at(0));
    assert!(disabled.status_since.is_none());
    assert_eq!(disabled.now, None);

    let enabled = h.clock.compact_context(true, h.at(0));
    assert_eq!(enabled.status_since.map(HashMap::len), Some(1));
    assert_eq!(enabled.now, Some(h.at(0)));
}

#[test]
fn multi_endpoint_isolation_tracks_identical_pane_ids_independently() {
    let mut h = Harness::new();
    let remote = ClientEndpointId::Remote("host-a".into());
    let ep_loc = endpoint_of(
        ClientEndpointId::Local,
        &[("p1", Working, Some(SYS - 180_000))],
    );
    let ep_rem = endpoint_of(remote.clone(), &[("p1", Blocked, Some(SYS - 30_000))]);
    h.sync_core("core-1", &[ep_loc, ep_rem.clone()], 0, SYS);
    h.assert_loc("p1", Working, Some(h.ago(0, 180)));
    h.assert_ep(&remote, "p1", Blocked, Some(h.ago(0, 30)));

    let ep_loc_next = endpoint_of(ClientEndpointId::Local, &[("p1", Idle, None)]);
    h.sync_core("core-1", &[ep_loc_next, ep_rem], 10, SYS + 10_000);
    h.assert_loc("p1", Idle, Some(h.at(10)));
    h.assert_ep(&remote, "p1", Blocked, Some(h.ago(0, 30)));
}
