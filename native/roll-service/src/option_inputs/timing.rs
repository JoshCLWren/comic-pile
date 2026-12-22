//! Checkout-wait versus query-time split for the Reading List snapshot log.
//!
//! `db::checkout` validates the pooled socket before the snapshot statement
//! runs, so a timer started before the checkout mixes connection acquisition
//! with SQL execution. Keep the two numbers separate (#7495).

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SnapshotTiming {
    pub checkout_us: u64,
    pub query_us: u64,
    pub elapsed_us: u64,
}

impl SnapshotTiming {
    /// Split one load into checkout wait and statement time.
    pub(crate) fn split(started: Instant, checkout_done: Instant, finished: Instant) -> Self {
        let elapsed = finished.saturating_duration_since(started);
        let checkout = checkout_done.saturating_duration_since(started);
        Self {
            checkout_us: micros(checkout),
            query_us: micros(elapsed.saturating_sub(checkout)),
            elapsed_us: micros(elapsed),
        }
    }
}

fn micros(duration: Duration) -> u64 {
    duration.as_micros() as u64
}

#[cfg(test)]
thread_local! {
    /// Test-local count of snapshot reads, so parallel tests do not see each
    /// other's statements when they assert a 304 skipped the list or graph
    /// query.
    static SNAPSHOT_STATEMENTS_ISSUED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Start one snapshot load, recording it for the focused no-query tests.
pub(crate) fn begin_snapshot() -> Instant {
    #[cfg(test)]
    SNAPSHOT_STATEMENTS_ISSUED.with(|count| count.set(count.get() + 1));
    Instant::now()
}

/// Number of snapshot loads recorded on the current test thread.
#[cfg(test)]
pub(crate) fn snapshot_statements_issued() -> u64 {
    SNAPSHOT_STATEMENTS_ISSUED.with(|count| count.get())
}

/// Emit the one summary line; `elapsed_us` stays the total for old readers.
pub(crate) fn log_inputs_loaded(timing: SnapshotTiming, unresolved_count: usize) {
    tracing::info!(
        query_count = 1,
        checkout_us = timing.checkout_us,
        query_us = timing.query_us,
        elapsed_us = timing.elapsed_us,
        unresolved_count,
        "Reading List inputs loaded"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tracing_subscriber::fmt::MakeWriter;

    #[derive(Clone, Default)]
    struct LogBuffer(Arc<Mutex<Vec<u8>>>);

    impl LogBuffer {
        fn text(&self) -> String {
            let bytes = self.0.lock().unwrap_or_else(|p| p.into_inner()).clone();
            String::from_utf8(bytes).expect("log lines are utf8")
        }
    }

    impl std::io::Write for LogBuffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for LogBuffer {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn split_attributes_checkout_wait_separately_from_query_time() {
        let started = Instant::now();
        let checkout_done = started + Duration::from_millis(40);
        let finished = started + Duration::from_millis(100);
        let timing = SnapshotTiming::split(started, checkout_done, finished);
        assert_eq!(timing.checkout_us, 40_000);
        assert_eq!(timing.query_us, 60_000);
        assert_eq!(timing.elapsed_us, 100_000);
    }

    #[test]
    fn summary_log_carries_checkout_and_query_fields() {
        let buffer = LogBuffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buffer.clone())
            .with_ansi(false)
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);
        let started = Instant::now();
        log_inputs_loaded(
            SnapshotTiming::split(
                started,
                started + Duration::from_millis(2),
                started + Duration::from_millis(5),
            ),
            7,
        );
        let logged = buffer.text();
        assert!(logged.contains("checkout_us=2000"), "{logged}");
        assert!(logged.contains("query_us=3000"), "{logged}");
        assert!(logged.contains("elapsed_us=5000"), "{logged}");
        assert!(logged.contains("unresolved_count=7"), "{logged}");
        assert!(logged.contains("Reading List inputs loaded"), "{logged}");
    }
}
