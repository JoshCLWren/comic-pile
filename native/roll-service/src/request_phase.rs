//! Per-request database phase timing (#7944).
//!
//! The ingress opens one accumulator per request and writes the totals on the
//! existing `request completed` line, next to its request ID. A slow request
//! then shows where its time went: waiting for a connection, proving it alive,
//! waiting for a lock, loading the reading snapshot, evaluating it, other SQL, or
//! the commit.
//!
//! Phases never overlap. A phase that runs inside another one is counted once,
//! under its own name. A phase cut short by an error or by the request deadline
//! still counts the time it used. Only durations are kept: no SQL, parameters,
//! tokens or reader data.

use std::{
    cell::Cell,
    future::Future,
    time::{Duration, Instant},
};

/// Where a request can spend database time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Pool wait, new connection or recycle. Includes failed attempts.
    Acquire,
    /// The `SELECT 1` that proves a checked-out connection is alive.
    Probe,
    /// Advisory and row locks of a write.
    Lock,
    /// Reading snapshot load and decode.
    Snapshot,
    /// Reading rules run on a loaded snapshot. Service CPU, not the database.
    Evaluate,
    /// Every other timed statement, with the small code between them.
    Sql,
    /// `COMMIT` and its answer.
    Commit,
}

/// Exclusive time per phase. `None` means the request never entered the phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PhaseTimes([Option<Duration>; 7]);

impl PhaseTimes {
    /// Whole milliseconds spent in `phase`, for one log field.
    pub(crate) fn ms(self, phase: Phase) -> Option<u64> {
        self.0[phase as usize].map(|time| time.as_millis() as u64)
    }

    fn total(self) -> Duration {
        self.0.iter().flatten().sum()
    }

    fn add(&mut self, phase: Phase, time: Duration) {
        let slot = &mut self.0[phase as usize];
        *slot = Some(slot.unwrap_or_default().saturating_add(time));
    }
}

tokio::task_local! {
    static TIMES: Cell<PhaseTimes>;
}

/// Run one request with its own accumulator and return the phase totals.
pub(crate) async fn measure<T>(request: impl Future<Output = T>) -> (T, PhaseTimes) {
    TIMES
        .scope(Cell::default(), async {
            let result = request.await;
            (result, TIMES.with(Cell::get))
        })
        .await
}

/// Records on drop, so `?` returns and a cancelled request still count.
pub(crate) struct Running {
    phase: Phase,
    started: Instant,
    /// Time already attributed when this phase began. Anything added since
    /// then belongs to a nested phase.
    before: Duration,
}

impl Running {
    fn start(phase: Phase) -> Self {
        Self {
            phase,
            started: Instant::now(),
            before: TIMES
                .try_with(|cell| cell.get().total())
                .unwrap_or_default(),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let elapsed = self.started.elapsed();
        let _ = TIMES.try_with(|cell| {
            let mut times = cell.get();
            let nested = times.total().saturating_sub(self.before);
            times.add(self.phase, elapsed.saturating_sub(nested));
            cell.set(times);
        });
    }
}

/// Hold a phase timer until the returned guard is dropped.
pub(crate) fn hold(phase: Phase) -> Running {
    Running::start(phase)
}

/// Time `work` as `phase`. Outside a measured request this only runs `work`.
pub(crate) async fn timed<T>(phase: Phase, work: impl Future<Output = T>) -> T {
    let _running = hold(phase);
    work.await
}

/// Time synchronous `work` as [`Phase::Evaluate`].
pub(crate) fn evaluated<T>(work: impl FnOnce() -> T) -> T {
    let _running = Running::start(Phase::Evaluate);
    work()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spin(at_least: Duration) {
        let started = Instant::now();
        while started.elapsed() < at_least {
            std::hint::spin_loop();
        }
    }

    #[tokio::test]
    async fn a_nested_phase_is_counted_once() {
        let nested = Duration::from_millis(20);
        let started = Instant::now();
        let ((), times) = measure(timed(Phase::Sql, async {
            timed(Phase::Lock, async { spin(nested) }).await;
        }))
        .await;
        let wall = started.elapsed();
        assert!(times.0[Phase::Lock as usize].unwrap() >= nested);
        assert!(times.0[Phase::Sql as usize].is_some());
        assert!(times.total() <= wall, "{times:?} counted time twice");
        assert_eq!(times.ms(Phase::Commit), None);
    }

    #[tokio::test]
    async fn concurrent_requests_keep_their_own_times() {
        let first = measure(async {
            timed(Phase::Acquire, tokio::task::yield_now()).await;
        });
        let second = measure(timed(Phase::Commit, tokio::task::yield_now()));
        let (((), first), ((), second)) = tokio::join!(first, second);
        assert!(first.ms(Phase::Acquire).is_some() && first.ms(Phase::Commit).is_none());
        assert!(second.ms(Phase::Commit).is_some() && second.ms(Phase::Acquire).is_none());
    }

    #[tokio::test]
    async fn a_phase_cut_short_still_counts() {
        let ((), times) = measure(async {
            let stuck = timed(Phase::Lock, std::future::pending::<()>());
            assert!(tokio::time::timeout(Duration::from_millis(5), stuck)
                .await
                .is_err());
        })
        .await;
        assert!(times.ms(Phase::Lock).unwrap() >= 5);
    }
}
