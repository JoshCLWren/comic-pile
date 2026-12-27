//! Vercel ingress construction shared by the deployed entry point and tests.
//!
//! The entry file (`api/native_api.rs`) is only a dispatch shim: it resolves
//! process state from the Vercel environment and hands requests to
//! [`ingress_app_with_dispatch`]. The route table built here — database-free
//! health/metrics/demo handlers, the retired-operation guard, the fallback
//! that delegates every other `/api/*` request to the one inner router
//! (#6754) and the ingress cache layer — is the production ingress, so
//! service-tree tests exercise the same stack the deployed function serves.

use crate::{
    auth::BackgroundTasks,
    demo, http_cache, metrics,
    request_phase::{self, Phase},
    AppState,
};
use axum::{
    extract::Request,
    http::{HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Extension, Json, Router,
};
use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};
use tower::Service;
use vercel_runtime::{axum::StreamingUtils, AppState as VercelState, Error, ResponseBody};

/// Compile-time build identity reported by the health probe.
///
/// The deployed entry point fills this from its build script (`env!` in
/// `api/native_api.rs`); tests pass their own values so the probe assertions
/// stay tied to the values the handler was constructed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildInfo {
    pub revision: &'static str,
    pub compiler: &'static str,
    pub lock_sha256: &'static str,
    pub package: &'static str,
    pub version: &'static str,
}

/// Preserve the ingress runtime header without wrapping the probe handler.
async fn mark_ingress_probe(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    if response.status() == StatusCode::OK {
        response
            .headers_mut()
            .insert("x-comicpile-api-runtime", HeaderValue::from_static("rust"));
    }
    response
}

/// The agreed per-request reading-snapshot byte budget (ADR R8, #7614).
const SNAPSHOT_BYTE_BUDGET: u64 = 100_000;

/// Session validation slower than this is a latency warning on any route.
///
/// Degraded auth is not only an auth problem (#7944): a wake-up that slows the
/// session read also slows whatever the reader actually asked for.
const SESSION_WAIT_MS: u64 = 1_000;

/// Capture identity before dispatch; never log the query, body or credentials.
/// Install this once on the outer transport, not on the nested app router.
pub(crate) async fn log_completion(mut request: Request, next: Next) -> Response {
    let started = std::time::Instant::now();
    let method = request.method().clone();
    let route = request.uri().path().to_owned();
    let agent = crate::db::transfer::summary::agent_class(
        request
            .headers()
            .get(axum::http::header::USER_AGENT)
            .and_then(|value| value.to_str().ok()),
    );
    let request_id = request
        .headers()
        .get("x-vercel-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
    // The auth extractor records into this shared slot during dispatch; request
    // extensions are not copied onto the response, so the slot is the handoff.
    let session_wait = crate::auth::SessionWait::default();
    request.extensions_mut().insert(session_wait.clone());
    let work = crate::db::snapshot_cost::measure(next.run(request));
    let (((response, snapshot), db_bytes), phases) =
        request_phase::measure(crate::db::transfer::measure(work)).await;
    crate::db::transfer::summary::record(&route, db_bytes);
    // Only a duration leaves the session guard: never a token, cookie or user.
    let session_ms = session_wait.elapsed().map(|wait| wait.as_millis() as u64);
    tracing::info!(
        %request_id,
        %method,
        %route,
        status = response.status().as_u16(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        db_bytes,
        agent,
        db_snapshot_result_bytes = snapshot.result_bytes,
        db_snapshot_queries = snapshot.queries,
        session_ms,
        db_acquire_ms = phases.ms(Phase::Acquire),
        db_probe_ms = phases.ms(Phase::Probe),
        db_lock_ms = phases.ms(Phase::Lock),
        db_snapshot_ms = phases.ms(Phase::Snapshot),
        evaluate_ms = phases.ms(Phase::Evaluate),
        db_sql_ms = phases.ms(Phase::Sql),
        db_commit_ms = phases.ms(Phase::Commit),
        "request completed"
    );
    if snapshot.result_bytes > SNAPSHOT_BYTE_BUDGET {
        // Name the route too: a budget breach has to be attributable to the
        // caller that paid it, not only to one deployment-wide log line.
        tracing::warn!(
            %request_id,
            %method,
            %route,
            db_snapshot_result_bytes = snapshot.result_bytes,
            db_snapshot_queries = snapshot.queries,
            budget_bytes = SNAPSHOT_BYTE_BUDGET,
            "reading snapshot results exceeded the per-action byte budget"
        );
    }
    if db_bytes > SNAPSHOT_BYTE_BUDGET {
        // The same per-action budget, measured on the wire for every
        // statement the request ran, not only the snapshot reads (#7614).
        tracing::warn!(
            %request_id,
            %method,
            %route,
            agent,
            db_bytes,
            budget_bytes = SNAPSHOT_BYTE_BUDGET,
            "request read more database bytes than the per-action budget"
        );
    }
    if session_ms.is_some_and(|wait| wait >= SESSION_WAIT_MS) {
        tracing::warn!(
            %request_id,
            %method,
            %route,
            status = response.status().as_u16(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            session_ms,
            "request waited on the reader's session"
        );
    }
    response
}

/// Unknown API paths must terminate in Rust without initializing Python or Neon.
async fn ingress_not_found() -> Response {
    let mut response = (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({"detail": "Not Found"})),
    )
        .into_response();
    response
        .headers_mut()
        .insert("x-comicpile-api-runtime", HeaderValue::from_static("rust"));
    response
}

/// Operations retired at the ingress itself (#4299, #4340, #5886). They answer the
/// JSON 404 without resolving state, which the inner router alone cannot do
/// for an exact method; every other path, including the tombstones in
/// `routes/retired_aliases.rs`, is delegated untouched. This list is the
/// single tombstone source for the ingress: the equivalence test parses it
/// and proves it stays disjoint from the inner registrations.
const RETIRED_AT_INGRESS: &[(&str, &str)] = &[
    ("GET", "/api/v2/roll/bootstrap"),
    ("HEAD", "/api/v2/roll/bootstrap"),
    ("POST", "/api/v2/readingSessions"),
    ("GET", "/api/v2/readingSessions"),
    ("HEAD", "/api/v2/readingSessions"),
    ("GET", "/api/v2/readingSessions/{session_id}"),
    ("HEAD", "/api/v2/readingSessions/{session_id}"),
    ("GET", "/api/v2/readingSessions/{session_id}/details"),
    ("HEAD", "/api/v2/readingSessions/{session_id}/details"),
    ("GET", "/api/v2/readingSessions/{session_id}/snapshots"),
    ("HEAD", "/api/v2/readingSessions/{session_id}/snapshots"),
    ("GET", "/api/v2/undo/{session_id}/snapshots"),
    ("HEAD", "/api/v2/undo/{session_id}/snapshots"),
    // #3230: the session-keyed undo restore is deleted; the event-keyed
    // correction (POST /api/v2/undo/snapshots/{snapshot_id}/restore) remains.
    (
        "POST",
        "/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore",
    ),
    ("POST", "/api/v2/roll/dismiss-pending"),
];

/// Whether this exact method/path pair is retired at the ingress.
fn retired_at_ingress(method: &Method, path: &str) -> bool {
    RETIRED_AT_INGRESS
        .iter()
        .any(|(retired_method, retired_path)| {
            if method.as_str() != *retired_method {
                return false;
            }
            // Match segment-wise, never a subtree: each `{placeholder}`
            // covers exactly one nonempty segment, so the live event-keyed
            // correction beside a retired session-keyed path stays shipped.
            let retired_segments: Vec<&str> = retired_path.split('/').collect();
            let path_segments: Vec<&str> = path.split('/').collect();
            retired_segments.len() == path_segments.len()
                && retired_segments
                    .iter()
                    .zip(path_segments.iter())
                    .all(|(retired, actual)| {
                        if retired.starts_with('{') && retired.ends_with('}') {
                            !actual.is_empty()
                        } else {
                            retired == actual
                        }
                    })
        })
}

/// Answer retired operations and non-`/api` paths before dispatch, so they
/// never initialize database state.
async fn ingress_guard(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if retired_at_ingress(request.method(), path) || !path.starts_with("/api/") {
        return ingress_not_found().await;
    }
    next.run(request).await
}

/// Dispatch one ingress request to the inner service router for `state`.
pub async fn dispatch_with_state(state: Arc<AppState>, request: Request) -> Response {
    dispatch_router(crate::router(state), request).await
}

/// Dispatch one request through an already-built inner router.
///
/// Building the application router registers every route family's Utoipa
/// metadata, so the deployed shim caches it per process instead of paying that
/// fixed cost on every request (#7495).
pub async fn dispatch_router(mut router: axum::Router, request: Request) -> Response {
    let mut response = match router.call(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    };
    response
        .headers_mut()
        .insert("x-comicpile-api-runtime", HeaderValue::from_static("rust"));
    response
}

/// Build the full Vercel ingress router around an explicit inner-router state.
///
/// This is the constructor production and tests both use; the deployed entry
/// point passes its environment-resolved dispatch instead via
/// [`ingress_app_with_dispatch`].
pub fn ingress_app(state: Arc<AppState>, build_info: BuildInfo) -> Router {
    let dispatch = move |request: Request| {
        let state = state.clone();
        async move { dispatch_with_state(state, request).await }
    };
    ingress_app_with_dispatch(build_info, dispatch)
}

/// The one Vercel ingress (#6754), around a caller-supplied dispatch handler.
///
/// Narrow infrastructure exceptions only: health, metrics and demo are
/// served without database state, so they stay registered here and never
/// reach `dispatch`. Except for the operations in [`retired_at_ingress`],
/// everything else — including the tombstones in
/// `routes/retired_aliases.rs` and retired surfaces with no registration
/// at all (such as the deleted Reading Plan routes) — is delegated
/// untouched to the single application router by the fallback, whose
/// 404 handling answers them. There is no per-family ingress registry.
pub fn ingress_app_with_dispatch<D, T>(build_info: BuildInfo, dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    crate::health::set_build_info(build_info);
    Router::new()
        .merge(
            crate::health::contract_routes()
                .split_for_parts()
                .0
                .route_layer(Extension(build_info))
                .route_layer(axum::middleware::from_fn(mark_ingress_probe)),
        )
        .merge(
            metrics::contract_routes()
                .split_for_parts()
                .0
                .route_layer(axum::middleware::from_fn(mark_ingress_probe)),
        )
        .merge(
            demo::contract_routes()
                .split_for_parts()
                .0
                .route_layer(axum::middleware::from_fn(mark_ingress_probe)),
        )
        .fallback(dispatch)
        .layer(axum::middleware::from_fn(ingress_guard))
        .layer(axum::middleware::from_fn(http_cache::ingress_default))
        .layer(axum::middleware::from_fn(log_completion))
}

/// Vercel's stock layer drops the per-invocation runtime state, which owns the
/// `wait_until` tracker. Background auth work (password-recovery email) is only
/// guaranteed to finish when it is registered there, so this service forwards
/// that state into every request as a [`BackgroundTasks`] extension before
/// dispatching to the router.
#[derive(Clone)]
pub struct NativeVercelService {
    router: Router,
}

impl NativeVercelService {
    pub fn new(router: Router) -> Self {
        Self { router }
    }
}

impl<B> Service<(VercelState, axum::http::Request<B>)> for NativeVercelService
where
    B: http_body::Body<Data = axum::body::Bytes> + Send + 'static,
    B::Error: Into<Error>,
{
    type Response = vercel_runtime::Response<ResponseBody>;
    type Error = Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, (state, request): (VercelState, axum::http::Request<B>)) -> Self::Future {
        let mut router = self.router.clone();
        Box::pin(async move {
            let (parts, body) = request.into_parts();
            let mut request = axum::http::Request::from_parts(parts, axum::body::Body::new(body));
            request
                .extensions_mut()
                .insert(BackgroundTasks::new(move |future| {
                    state.wait_until(future);
                }));
            let response = match router.call(request).await {
                Ok(response) => response,
                Err(never) => match never {},
            };
            StreamingUtils::process_response(response).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, routing::get};

    /// The deployed shim caches the built router and hands each request to
    /// `dispatch_router`; a reused router must still answer and mark runtime.
    #[tokio::test]
    async fn dispatch_router_reuses_a_built_router_for_every_request() {
        let router = Router::new().route("/probe", get(|| async { "ok" }));
        for _ in 0..2 {
            let response = dispatch_router(
                router.clone(),
                Request::builder()
                    .uri("/probe")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()["x-comicpile-api-runtime"], "rust");
        }
    }
}
