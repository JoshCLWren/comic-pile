//! Request-scoped identity and database phase timings (#7944).
//!
//! Vercel interleaves concurrent invocations in one log stream, and checkout
//! warnings emitted before a handler runs have no route or request ID of their
//! own. One task-local context installed at ingress carries the exact
//! `x-vercel-id` (or a generated UUID) down through authentication, pool
//! recovery, probes, locks, snapshot reads, statement execution and commit.
//! Every phase record carries its elapsed time and offset from request start,
//! so a completed or deadline-exceeded request shows where its wall-clock
//! budget went without logging SQL, parameters or reader data.

use serde_json::Value;
use std::{
    future::Future,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Phase {
    pub phase: &'static str,
    pub elapsed_ms: u64,
    pub offset_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<&'static str>,
}

#[derive(Debug)]
struct Context {
    request_id: Arc<str>,
    started: Instant,
    phases: Mutex<Vec<Phase>>,
}

impl Context {
    fn record(&self, phase: &'static str, elapsed: Duration, detail: Option<&'static str>) {
        let mut phases = self
            .phases
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        phases.push(Phase {
            phase,
            elapsed_ms: elapsed.as_millis() as u64,
            offset_ms: self
                .started
                .elapsed()
                .saturating_sub(elapsed)
                .as_millis() as u64,
            detail,
        });
    }

    fn phases_json(&self) -> Value {
        Value::Array(
            self.phases
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .cloned()
                .map(|phase| {
                    serde_json::to_value(phase).unwrap_or_else(|_| Value::Null)
                })
                .collect(),
        )
    }
}

tokio::task_local! {
    static CONTEXT: Arc<Context>;
}

/// Run `future` with this request's identity and phase accumulator.
///
/// A nested scope (direct router call behind the Vercel ingress) keeps the
/// existing request ID rather than minting a second one, so every log line in
/// one request shares one exact identity. Returns the accumulated phases for
/// the outer boundary that emits the completion record.
pub(crate) async fn scope<T>(
    request_id: Option<Arc<str>>,
    future: impl Future<Output = T>,
) -> (T, Arc<str>, Value) {
    if let Ok(context) = CONTEXT.try_with(Arc::clone) {
        return (future.await, Arc::clone(&context.request_id), context.phases_json());
    }
    let request_id =
        request_id.unwrap_or_else(|| Arc::from(uuid::Uuid::new_v4().to_string()));
    let context = Arc::new(Context {
        request_id: Arc::clone(&request_id),
        started: Instant::now(),
        phases: Mutex::new(Vec::new()),
    });
    let result = CONTEXT.scope(context.clone(), future).await;
    (result, request_id, context.phases_json())
}

/// Exact request ID already installed for this in-flight request.
pub(crate) fn request_id() -> Option<Arc<str>> {
    CONTEXT.try_with(|context| Arc::clone(&context.request_id)).ok()
}

/// Request ID for a log line, or `fallback` outside an HTTP request.
pub(crate) fn request_id_or(fallback: &'static str) -> Arc<str> {
    request_id().unwrap_or_else(|| Arc::from(fallback))
}

/// Phases recorded so far by this in-flight request.
pub(crate) fn phases_json() -> Value {
    CONTEXT
        .try_with(|context| context.phases_json())
        .unwrap_or_else(|_| Value::Array(Vec::new()))
}

fn record(phase: &'static str, elapsed: Duration, detail: Option<&'static str>) {
    let _ = CONTEXT.try_with(|context| context.record(phase, elapsed, detail));
}

/// Time one phase until the guard drops, including early `?` returns and
/// cancellation.
pub(crate) struct PhaseGuard {
    phase: &'static str,
    started: Instant,
    detail: Option<&'static str>,
}

pub(crate) fn phase(phase: &'static str) -> PhaseGuard {
    PhaseGuard {
        phase,
        started: Instant::now(),
        detail: None,
    }
}

impl Drop for PhaseGuard {
    fn drop(&mut self) {
        record(self.phase, self.started.elapsed(), self.detail);
    }
}

/// Time one async phase with an optional stable detail label.
pub(crate) async fn timed<T>(
    phase: &'static str,
    detail: Option<&'static str>,
    future: impl Future<Output = T>,
) -> T {
    let _guard = PhaseGuard {
        phase,
        started: Instant::now(),
        detail,
    };
    future.await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn concurrent_requests_keep_their_own_id_and_phases() {
        let first = scope(Some(Arc::from("alpha")), async {
            let _guard = phase("lock");
            tokio::task::yield_now().await;
            timed("sql", None, async { request_id() }).await
        });
        let second = scope(Some(Arc::from("beta")), async {
            timed("commit", None, async { request_id() }).await
        });
        let ((first_id, first_phases), (second_id, second_phases)) =
            tokio::join!(first, second);
        assert_eq!(first_id.as_deref(), Some("alpha"));
        assert_eq!(second_id.as_deref(), Some("beta"));
        assert_eq!(first_phases.as_array().unwrap().len(), 2);
        // Inner phases complete (and record) before their enclosing phase.
        assert_eq!(first_phases[0]["phase"], "sql");
        assert_eq!(first_phases[1]["phase"], "lock");
        assert_eq!(second_phases.as_array().unwrap().len(), 1);
        assert_eq!(second_phases[0]["phase"], "commit");
        assert!(request_id().is_none());
    }
}
