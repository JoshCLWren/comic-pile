//! Probe budget for database checkout recovery (#8293).

use super::checkout_attempt_timeout;
use std::time::Duration;

/// Budget for one connection probe (#8293): the time left in the shared
/// request deadline, minus the one slice [`checkout_attempt_timeout`]
/// reserves for a replacement attempt and the handler, capped by the
/// configured request timeout.
///
/// A cold database (Neon waking after sleep) answers the probe only once it
/// is up, which can take most of the request window: on 2026-12-28 three
/// probes capped at a fixed 2s gave up after about 6s of a 10s deadline.
/// Waiting on the socket already in hand is what lets that request succeed,
/// so the first probe now gets the remaining deadline less the reserve
/// (7.5s of a fresh 10s window) instead of a fixed cap. The reserve keeps a
/// genuinely half-open socket replaceable inside the same deadline, and the
/// request-timeout cap keeps a long-deadline route from hanging a probe for
/// its whole window. No new constant: both bounds derive from the existing
/// request deadline and request timeout setting.
pub(crate) fn probe_timeout(remaining: Duration, attempts_left: u32, cap: Duration) -> Duration {
    remaining
        .saturating_sub(checkout_attempt_timeout(remaining, attempts_left, cap))
        .min(cap)
}


#[cfg(test)]
mod tests {
    use super::probe_timeout;
    use std::time::Duration;

    /// #8293: a cold-start probe uses the remaining request deadline rather
    /// than the old fixed 2s cap, while keeping one slice in reserve so a
    /// half-open socket can still be replaced and the handler can run.
    #[test]
    fn probe_timeout_uses_the_remaining_request_deadline() {
        let secs = Duration::from_secs;
        let cap = secs(10);
        // Fresh 10s window, three attempts left: 7.5s, not the fixed 2s
        // that gave up at about 6s on 2026-12-28.
        assert_eq!(
            probe_timeout(cap, 3, cap),
            Duration::from_millis(7_500)
        );
        assert!(probe_timeout(cap, 3, cap) > secs(2));
        // Later attempts draw from what is actually left: after a hung
        // first probe 2.5s remains, and the second probe keeps a slice of
        // that in reserve instead of resetting to a fixed cap.
        assert_eq!(
            probe_timeout(Duration::from_millis(2_500), 2, cap),
            Duration::from_nanos(1_666_666_667)
        );
        // A smaller configured request timeout scales the probe with it;
        // no separate constant needs retuning.
        assert_eq!(
            probe_timeout(secs(4), 3, secs(4)),
            secs(3)
        );
        // A long-deadline route never hangs one probe past the configured
        // request timeout.
        assert_eq!(probe_timeout(secs(120), 3, cap), cap);
        // No budget left, no probe.
        assert_eq!(probe_timeout(Duration::ZERO, 3, cap), Duration::ZERO);
    }
}
