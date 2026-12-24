//! Stop PostgreSQL work when the request that started it ends early (#7621).
//!
//! Dropping a pooled connection closes only the client socket. The backend
//! keeps running its statement until it next writes to that socket, so a
//! request that the client left (or that ran out its deadline) still pays the
//! full query cost.
//!
//! Each request runs inside [`Cancellable`]. [`registered`] records the cancel
//! token of every connection the request checks out. When the request future
//! drops before it completes, [`Cancellable`] sends a PostgreSQL cancel request
//! for each connection the request still owns, and logs `request cancelled`
//! with the route and the elapsed time.
//!
//! A cancelled connection is marked as poisoned. The pool `pre_recycle` hook
//! ([`pre_recycle`]) discards it at its next checkout, so a late cancel request
//! never reaches a statement of a later request. The same hook clears the
//! owner of every connection it hands out again, so a request never cancels a
//! connection that it already gave back and that another request now uses.

use deadpool_postgres::{ClientWrapper, HookError, Metrics, Object};
use postgres_native_tls::MakeTlsConnector;
use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio_postgres::CancelToken;

/// How long a poisoned mark waits for its connection to come back to the
/// pool. A connection that the pool closed on its own never returns, so its
/// mark is pruned after this time.
const POISON_TTL: Duration = Duration::from_secs(600);

tokio::task_local! {
    /// Identity of the in-flight HTTP request, installed by [`Cancellable`].
    static REQUEST: u64;
}

static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);
static TLS: OnceLock<MakeTlsConnector> = OnceLock::new();

/// Connections are keyed by their creation instant. The pool sets it once per
/// physical connection and both the checked-out object and the recycle hook
/// can read it. Two connections that share an instant only cost an extra
/// discard, never a wrong cancel: a cancel needs an owner entry for this
/// request, and the hook removes that entry before it hands the connection out.
type ConnectionKey = Instant;

#[derive(Default)]
struct Registry {
    owners: HashMap<ConnectionKey, (u64, CancelToken)>,
    poisoned: HashMap<ConnectionKey, Instant>,
}

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Install the TLS connector that cancel requests use. The first pool wins.
/// Every pool in one process uses the same TLS settings.
pub(crate) fn install_tls(tls: MakeTlsConnector) {
    let _ = TLS.set(tls);
}

/// Record that the current request owns `connection`, then hand it back.
/// The pool checkout calls this for every connection it acquires. Outside a
/// request (startup, tooling, background tasks) nothing is recorded. A
/// connection that later fails its probe is discarded: its entry goes when the
/// request ends, and a stale poisoned mark goes after [`POISON_TTL`].
pub(crate) fn registered(connection: Object) -> Object {
    if let Ok(request) = REQUEST.try_with(|request| *request) {
        let key = Object::metrics(&connection).created;
        let token = connection.cancel_token();
        registry().owners.insert(key, (request, token));
    }
    connection
}

/// Pool `pre_recycle` hook: discard a poisoned connection, and clear the
/// owner of any other connection before the pool hands it out again.
pub(crate) fn pre_recycle(
    _client: &mut ClientWrapper,
    metrics: &Metrics,
) -> Result<(), HookError> {
    let mut registry = registry();
    if registry.poisoned.remove(&metrics.created).is_some() {
        return Err(HookError::Message(
            "connection belonged to a cancelled request".into(),
        ));
    }
    registry.owners.remove(&metrics.created);
    Ok(())
}

/// A request future that cancels its PostgreSQL statements when it is dropped
/// before it completes.
pub(crate) struct Cancellable<F: Future> {
    inner: Pin<Box<F>>,
    request: u64,
    request_id: std::sync::Arc<str>,
    route: String,
    started: Instant,
    done: bool,
}

impl<F: Future> Cancellable<F> {
    pub(crate) fn new(route: String, request_id: std::sync::Arc<str>, future: F) -> Self {
        Self {
            inner: Box::pin(future),
            request: NEXT_REQUEST.fetch_add(1, Ordering::Relaxed),
            request_id,
            route,
            started: Instant::now(),
            done: false,
        }
    }
}

impl<F: Future> Future for Cancellable<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let inner = &mut this.inner;
        let poll = REQUEST.sync_scope(this.request, || inner.as_mut().poll(context));
        if poll.is_ready() && !this.done {
            this.done = true;
            release(this.request);
        }
        poll
    }
}

impl<F: Future> Drop for Cancellable<F> {
    // This body runs before the fields drop. The request still holds its
    // connections here, so none of them is back in the pool yet.
    fn drop(&mut self) {
        if !self.done {
            abort(
                self.request,
                &self.request_id,
                &self.route,
                self.started.elapsed(),
            );
        }
    }
}

/// The request completed: its connections are back in the pool and idle.
fn release(request: u64) {
    registry().owners.retain(|_, (owner, _)| *owner != request);
}

fn abort(request: u64, request_id: &str, route: &str, elapsed: Duration) {
    let tokens = {
        let mut registry = registry();
        let now = Instant::now();
        registry
            .poisoned
            .retain(|_, marked| now.duration_since(*marked) < POISON_TTL);
        let keys: Vec<ConnectionKey> = registry
            .owners
            .iter()
            .filter(|(_, (owner, _))| *owner == request)
            .map(|(key, _)| *key)
            .collect();
        let mut tokens = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some((_, token)) = registry.owners.remove(&key) {
                registry.poisoned.insert(key, now);
                tokens.push(token);
            }
        }
        tokens
    };
    tracing::warn!(
        request_id,
        route,
        elapsed_ms = elapsed.as_millis() as u64,
        cancelled_connections = tokens.len(),
        db_phases = %crate::request_trace::phases_json(),
        "request cancelled"
    );
    if tokens.is_empty() {
        return;
    }
    let (Ok(runtime), Some(tls)) = (tokio::runtime::Handle::try_current(), TLS.get()) else {
        return;
    };
    for token in tokens {
        let tls = tls.clone();
        runtime.spawn(async move {
            if let Err(error) = token.cancel_query(tls).await {
                tracing::debug!(
                    error_kind = crate::error_kind(&error),
                    "database cancel request failed"
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn completed_request_releases_its_owner_entries() {
        let future = Cancellable::new("/test".into(), "test-request".into(), async { 7 });
        let request = future.request;
        assert_eq!(future.await, 7);
        assert!(registry()
            .owners
            .values()
            .all(|(owner, _)| *owner != request));
    }

    #[tokio::test]
    async fn request_identity_is_visible_inside_the_future() {
        let seen = Cancellable::new(
            "/test".into(),
            "test-request".into(),
            async { REQUEST.try_with(|id| *id).ok() },
        );
        let request = seen.request;
        assert_eq!(seen.await, Some(request));
        assert!(REQUEST.try_with(|id| *id).is_err());
    }
}
