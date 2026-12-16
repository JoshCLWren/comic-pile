//! Observes production's per-attempt recovery warning so a test can wait on
//! the retry itself instead of sleeping past a pool timeout.
//!
//! Split out of `pool_recovery.rs`, which is under a file-size ratchet.

use comicpile_roll_service::test_support;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, OnceLock,
};
use tracing::{Event, Subscriber};
use tracing_subscriber::{
    layer::{Context, Layer, SubscriberExt},
    registry::LookupSpan,
};

/// Fields of one `warn_recovery` event that prove a first acquire failed and
/// is about to be retried.
#[derive(Default)]
struct RetryFields {
    retrying: bool,
    acquire_stage: bool,
    first_attempt: bool,
}

impl tracing::field::Visit for RetryFields {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "stage" {
            self.acquire_stage = value == "acquire";
        }
    }

    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        if field.name() == "attempt" {
            self.first_attempt = value == 1;
        }
    }

    fn record_i64(&mut self, field: &tracing::field::Field, value: i64) {
        if field.name() == "attempt" {
            self.first_attempt = value == 1;
        }
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.retrying = format!("{value:?}").contains("database recovery retrying");
        }
    }
}

/// Counts first-acquire retry warnings emitted by `db::checkout`.
#[derive(Clone)]
struct AcquireRetryCounter(Arc<AtomicUsize>);

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for AcquireRetryCounter {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut fields = RetryFields::default();
        event.record(&mut fields);
        if fields.retrying && fields.acquire_stage && fields.first_attempt {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Process-wide counter of first-acquire retry warnings, installed once.
///
/// The counter only ever grows, so callers snapshot it before spawning the
/// checkout under test and wait for the snapshot to advance — that advance
/// is production's own proof that the first acquisition failed.
pub(super) fn acquire_retry_counter() -> Arc<AtomicUsize> {
    static COUNTER: OnceLock<Arc<AtomicUsize>> = OnceLock::new();
    COUNTER
        .get_or_init(|| {
            let counter = Arc::new(AtomicUsize::new(0));
            let _ = tracing::subscriber::set_global_default(
                tracing_subscriber::registry().with(AcquireRetryCounter(counter.clone())),
            );
            counter
        })
        .clone()
}

/// Wait until `counter` advances past `before` — a first acquisition has
/// failed and its retry is starting. The shared hang-guard bound is solely
/// the fail-fast deadline; pacing is cooperative yields between observations.
pub(super) async fn wait_for_first_acquire_retry(counter: &AtomicUsize, before: usize) {
    let deadline = std::time::Instant::now() + test_support::HANG_GUARD_TIMEOUT;
    loop {
        if counter.load(Ordering::SeqCst) > before {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "first acquisition retry was not observed"
        );
        tokio::task::yield_now().await;
    }
}
