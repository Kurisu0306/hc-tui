//! The Waiting worker's wire calls: `machine.exec` stdout arrives
//! base64, `file.read` returns plain `text`, and a relative
//! `file.read` resolves against the core's working directory — so the
//! machine's home is probed for the sessions path (kept once found,
//! retried after a backoff while it fails). Every call carries a per-probe deadline and returns `None`
//! on any failure: a failed exec or read is not evidence either way.

use hc_proto::client::Client;
use serde_json::json;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Per-call deadline for a probe: a stalled exec or read must not
/// hold the cycle open.
pub(super) const OP: Duration = Duration::from_secs(5);

/// Standard-alphabet base64 decode, shared with the worktree actions.
pub(super) use crate::selection::base64_decode;

/// `ExecResult.stdout` as text, `None` on any failure.
pub(super) async fn exec_stdout(
    conn: &Client,
    machine: &Option<String>,
    argv: &[&str],
) -> Option<String> {
    let result = conn
        .call_timeout(
            "machine.exec",
            Some(json!({"argv": argv, "on": machine, "timeout": OP.as_secs_f64()})),
            OP,
        )
        .await
        .ok()?;
    String::from_utf8(base64_decode(result["stdout"].as_str()?)?).ok()
}

/// `FileReadResult.text`, `None` on any failure — a missing sessions
/// file simply means this process has none.
pub(super) async fn read_file(
    conn: &Client,
    machine: &Option<String>,
    path: String,
) -> Option<String> {
    conn.call_timeout(
        "file.read",
        Some(json!({"path": path, "on": machine, "limit": 8192})),
        OP,
    )
    .await
    .ok()?
    .get("text")
    .and_then(|text| text.as_str())
    .map(str::to_owned)
}

/// How long a failed home lookup is trusted before the next try: an
/// offline machine must not cost an exec deadline on every cycle.
pub(super) const HOME_RETRY: Duration = Duration::from_secs(30);

/// One machine's home lookup: a found home lasts for the connection,
/// a failure only until its retry time.
enum Home {
    Found(String),
    FailedAt(Instant),
}

/// Home directories per machine, cleared when the connection is
/// reopened. A pure value so the retry rule is testable without a client.
#[derive(Default)]
pub(super) struct HomeCache {
    homes: BTreeMap<Option<String>, Home>,
}

impl HomeCache {
    pub(super) fn clear(&mut self) {
        self.homes.clear();
    }

    /// Whether the machine must be probed now: never looked up, or the
    /// last lookup failed at least `HOME_RETRY` ago.
    pub(super) fn lookup_needed(&self, machine: &Option<String>, now: Instant) -> bool {
        match self.homes.get(machine) {
            None => true,
            Some(Home::Found(_)) => false,
            Some(Home::FailedAt(at)) => now.saturating_duration_since(*at) >= HOME_RETRY,
        }
    }

    pub(super) fn record(&mut self, machine: &Option<String>, home: Option<String>, now: Instant) {
        let entry = home.map_or(Home::FailedAt(now), Home::Found);
        self.homes.insert(machine.clone(), entry);
    }

    pub(super) fn get(&self, machine: &Option<String>) -> Option<&str> {
        match self.homes.get(machine)? {
            Home::Found(home) => Some(home),
            Home::FailedAt(_) => None,
        }
    }
}

/// The machine's home directory: probed once per connection once it
/// is found, retried after `HOME_RETRY` while the lookup fails.
pub(super) async fn home_of<'a>(
    conn: &Client,
    machine: &Option<String>,
    homes: &'a mut HomeCache,
) -> Option<&'a str> {
    if homes.lookup_needed(machine, Instant::now()) {
        let home = exec_stdout(conn, machine, &["sh", "-c", "printf %s \"$HOME\""])
            .await
            .map(|out| out.trim().to_owned())
            .filter(|out| !out.is_empty());
        homes.record(machine, home, Instant::now());
    }
    homes.get(machine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_through_the_local_encoder() {
        for bytes in [b"ps listing\n".as_slice(), b"", &[0u8; 7], &[255u8; 5]] {
            let encoded = crate::selection::base64_encode(bytes);
            assert_eq!(base64_decode(&encoded).as_deref(), Some(bytes), "{encoded}");
        }
        assert_eq!(base64_decode("Zg"), Some(b"f".to_vec()));
        assert_eq!(base64_decode("Z m 8 ="), Some(b"fo".to_vec()));
        assert_eq!(base64_decode("!bad"), None);
    }

    fn machine(name: &str) -> Option<String> {
        Some(name.to_owned())
    }

    #[test]
    fn failed_home_lookup_is_retried_only_after_the_backoff() {
        let (mut homes, t0) = (HomeCache::default(), Instant::now());
        let host = machine("host-a");
        assert!(homes.lookup_needed(&host, t0));
        homes.record(&host, None, t0);
        assert_eq!(homes.get(&host), None);
        assert!(!homes.lookup_needed(&host, t0));
        assert!(!homes.lookup_needed(&host, t0 + HOME_RETRY - Duration::from_millis(1)));
        assert!(homes.lookup_needed(&host, t0 + HOME_RETRY));
    }

    #[test]
    fn found_home_is_kept_and_never_probed_again() {
        let (mut homes, t0) = (HomeCache::default(), Instant::now());
        let host = machine("host-a");
        homes.record(&host, None, t0);
        homes.record(&host, Some("/home/user".into()), t0 + HOME_RETRY);
        assert_eq!(homes.get(&host), Some("/home/user"));
        assert!(!homes.lookup_needed(&host, t0 + HOME_RETRY * 1000));
    }

    #[test]
    fn machines_are_looked_up_independently() {
        let (mut homes, t0) = (HomeCache::default(), Instant::now());
        let (local, host) = (None, machine("host-a"));
        homes.record(&local, Some("/home/alice".into()), t0);
        homes.record(&host, None, t0);
        assert_eq!(homes.get(&local), Some("/home/alice"));
        assert!(!homes.lookup_needed(&local, t0 + HOME_RETRY));
        assert!(homes.lookup_needed(&host, t0 + HOME_RETRY));
        assert!(homes.lookup_needed(&machine("host-b"), t0));
    }

    #[test]
    fn clearing_on_reconnect_forgets_homes_and_failures() {
        let (mut homes, t0) = (HomeCache::default(), Instant::now());
        let (host, other) = (machine("host-a"), machine("host-b"));
        homes.record(&host, Some("/home/user".into()), t0);
        homes.record(&other, None, t0);
        homes.clear();
        assert_eq!(homes.get(&host), None);
        assert!(homes.lookup_needed(&host, t0));
        assert!(homes.lookup_needed(&other, t0));
    }
}
