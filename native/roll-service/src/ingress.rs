//! Vercel ingress construction shared by the deployed entry point and tests.
//!
//! The entry file (`api/native_api.rs`) is only a dispatch shim: it resolves
//! process state from the Vercel environment and hands requests to
//! [`ingress_app_with_dispatch`]. The route table built here — database-free
//! health/metrics/demo handlers, the retired-route JSON 404 pins, the
//! per-family ingress allowlist, the fallback and the ingress cache layer —
//! is the production ingress, so service-tree tests exercise the same stack
//! the deployed function serves.

use crate::{auth::BackgroundTasks, demo, http_cache, metrics, routes, AppState};
use axum::{
    extract::{OriginalUri, Request},
    http::{Extensions, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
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

/// Drop outer-router `UrlParams` before the inner service router matches the
/// same `{thread_id}` pattern. axum 0.8 extends nested path params, so leaving
/// the ingress params in place makes `Path<i32>` see two arguments and return
/// its built-in 500. Keep only `BackgroundTasks`, which the Vercel service
/// inserts for post-response auth work; every other inner extractor reads
/// router state, headers, or the inner match.
fn prepare_inner_request(request: Request) -> Request {
    let (mut parts, body) = request.into_parts();
    let background = parts.extensions.remove::<BackgroundTasks>();
    parts.extensions = Extensions::new();
    if let Some(background) = background {
        parts.extensions.insert(background);
    }
    Request::from_parts(parts, body)
}

/// Dispatch one ingress request to the inner service router for `state`.
pub async fn dispatch_with_state(state: Arc<AppState>, request: Request) -> Response {
    let request = prepare_inner_request(request);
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

/// Build the ingress router around a caller-supplied dispatch handler.
///
/// `dispatch` receives every allowlisted request after
/// [`prepare_inner_request`] semantics have been applied by the caller.
pub fn ingress_app_with_dispatch<D, T>(build_info: BuildInfo, dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    let router = Router::new()
        .route(
            "/api/v2/health",
            get(move || async move { health_response(build_info) }),
        )
        .route("/api/metrics", get(ingress_metrics))
        // #5958: the v1 mapping preview/commit and plan-projection aliases are
        // retired; only the AIP-136 v2 custom methods remain mounted.
        // #5715: the Vercel entry has its own route table. Without a matching
        // catch-all the canonical custom method falls through to
        // ingress_not_found; axum requires a capture to own its whole segment.
        .route(
            "/api/v2/continuityPlans/{*custom_method}",
            post(dispatch.clone()),
        )
        .route("/api/v2/demo-roll", get(ingress_demo))
        // #5958: retired method pins matching the inner router. They overlap
        // the still-owned v1 thread paths, so an explicit ingress_not_found is
        // required for a 404 rather than a 405.
        // #4299: retired session-init POST; GET List owns the path, so pin a 404.
        .route("/api/v2/readingSessions", post(ingress_not_found))
        .route("/api/v1/threads/check-duplicates", post(ingress_not_found))
        .route("/api/v1/threads/groups:batch", post(ingress_not_found))
        // #5934: the retired reactivate writer overlaps the still-owned
        // POST /api/v1/threads/{thread_id} action dispatcher, so pin the
        // ingress to the Rust JSON 404 as well as the inner router.
        .route("/api/v1/threads/reactivate", post(ingress_not_found))
        .route("/api/v1/threads/{thread_id}", put(ingress_not_found))
        .route("/api/v1/threads/{thread_id}", delete(ingress_not_found))
        // #5972: the v1 thread detail read is retired but the POST action
        // dispatcher still owns this path; pin GET to the JSON 404.
        .route("/api/v1/threads/{thread_id}", get(ingress_not_found))
        // #6502: the v1 CBL comparison POST and reading-list candidate read are
        // retired. The canonical operations are POST /api/v2/cblSources:compare
        // (#6499) and GET /api/v2/reading-lists/{list_id}/cblCandidates (#6500).
        // The compare POST overlaps the still-owned
        // GET /api/v1/issue-identity/cbl-sources/{list_id} ingress route, so an
        // explicit JSON 404 pin is required instead of axum's 405 fallback.
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            post(ingress_not_found),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            get(ingress_not_found),
        );
    routes::ingress_all(router, dispatch)
        .fallback(ingress_not_found)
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
