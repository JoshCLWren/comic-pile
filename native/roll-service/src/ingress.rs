//! Vercel ingress construction shared by the deployed entry point and tests.
//!
//! The entry file (`api/native_api.rs`) is only a dispatch shim: it resolves
//! process state from the Vercel environment and hands requests to
//! [`ingress_app_with_dispatch`]. The route table built here — database-free
//! health/metrics/demo handlers, the retired-operation guard, the fallback
//! that delegates every other `/api/*` request to the one inner router
//! (#6754) and the ingress cache layer — is the production ingress, so
//! service-tree tests exercise the same stack the deployed function serves.

use crate::{auth::BackgroundTasks, demo, http_cache, metrics, AppState};
use axum::{
    extract::{OriginalUri, Request},
    http::{HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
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

fn health_response(build_info: BuildInfo) -> Response {
    let mut response = Json(serde_json::json!({
        "status": "ok",
        "runtime": "rust",
        "service": "roll",
        "build": {
            "revision": build_info.revision,
            "compiler": build_info.compiler,
            "lock_sha256": build_info.lock_sha256,
            "package": build_info.package,
            "version": build_info.version
        },
        "process": {
            "executable": std::env::current_exe().ok()
                .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned())),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH
        }
    }))
    .into_response();
    response
        .headers_mut()
        .insert("x-comicpile-api-runtime", HeaderValue::from_static("rust"));
    response
}

/// Serve the guest fixture without constructing database or auth state.
async fn ingress_demo() -> Response {
    let mut response = demo::read_demo_roll().await.into_response();
    response
        .headers_mut()
        .insert("x-comicpile-api-runtime", HeaderValue::from_static("rust"));
    eprintln!("native_api route=/api/v2/demo-roll runtime=rust status=200");
    response
}

/// Serve simple startup metrics without requiring database or auth state.
async fn ingress_metrics(method: Method, OriginalUri(uri): OriginalUri) -> Response {
    let path = uri.path().to_owned();
    let mut response = metrics::get_metrics().await.into_response();
    response
        .headers_mut()
        .insert("x-comicpile-api-runtime", HeaderValue::from_static("rust"));
    if method == Method::GET {
        eprintln!("native_api route={} runtime=rust status=200", path);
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
    let mut inner = crate::router(state);
    let mut response = match inner.call(request).await {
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
    Router::new()
        .route(
            "/api/v2/health",
            get(move || async move { health_response(build_info) }),
        )
        .route("/api/metrics", get(ingress_metrics))
        .route("/api/v2/demo-roll", get(ingress_demo))
        .fallback(dispatch)
        .layer(axum::middleware::from_fn(ingress_guard))
        .layer(axum::middleware::from_fn(http_cache::ingress_default))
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
