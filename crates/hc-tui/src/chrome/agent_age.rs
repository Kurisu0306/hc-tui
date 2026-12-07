// Derived from the herdr fork's src/agent_state_time.rs (Apache-2.0).
//! How long ago an agent last changed state.
//!
//! The core stamps the wall-clock time of each status change (`status_ms` on a terminal); the
//! agents list shows it as a compact age at the right edge of the row.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Ages count whole minutes, so a quiet sidebar that shows any is redrawn twice a minute.
pub(crate) const AGENT_AGE_REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// Text columns a row keeps beside its age; a narrower row shows no age.
pub(crate) const AGE_MIN_TEXT_WIDTH: u16 = 8;

pub(crate) fn unix_ms_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Compact age such as `now`, `5m`, `3h`, or `2d`. A change stamped after `now_ms`, as a machine
/// with a faster clock can report, reads as `now`.
pub(crate) fn age_label(changed_at_ms: u64, now_ms: u64) -> String {
    let minutes = now_ms.saturating_sub(changed_at_ms) / 60_000;
    match minutes {
        0 => "now".to_owned(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: u64 = 60_000;

    #[test]
    fn age_uses_the_largest_whole_unit() {
        let now = 10 * 24 * 60 * MINUTE;
        for (elapsed, expected) in [
            (0, "now"),
            (MINUTE - 1, "now"),
            (MINUTE, "1m"),
            (59 * MINUTE, "59m"),
            (60 * MINUTE, "1h"),
            (23 * 60 * MINUTE + 59 * MINUTE, "23h"),
            (24 * 60 * MINUTE, "1d"),
            (9 * 24 * 60 * MINUTE, "9d"),
        ] {
            assert_eq!(age_label(now - elapsed, now), expected, "elapsed {elapsed}");
        }
    }

    #[test]
    fn change_from_a_faster_clock_reads_as_now() {
        assert_eq!(age_label(5 * MINUTE, MINUTE), "now");
    }
}
