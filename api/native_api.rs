//! Vercel's native Rust ingress for the Roll endpoint cutover.
//! The health probe never reads database configuration.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
use axum::{
    extract::{OriginalUri, Request},
    http::{Extensions, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use comicpile_roll_service::{
    auth::BackgroundTasks, config::Config, demo, router as roll_router, AppState,
};
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, OnceLock},
    task::{Context, Poll},
};
use tower::Service;
use vercel_runtime::{axum::StreamingUtils, AppState as VercelState, Error, ResponseBody};

async fn native_health() -> Response {
    let mut response = Json(serde_json::json!({
        "status": "ok",
        "runtime": "rust",
        "service": "roll",
        "build": {
            "revision": env!("COMICPILE_SOURCE_REVISION"),
            "compiler": env!("COMICPILE_COMPILER"),
            "lock_sha256": env!("COMICPILE_LOCK_SHA256"),
            "package": env!("CARGO_PKG_NAME"),
            "version": env!("CARGO_PKG_VERSION")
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
async fn native_demo() -> Response {
    let mut response = demo::read_demo_roll().await.into_response();
    response
        .headers_mut()
        .insert("x-comicpile-api-runtime", HeaderValue::from_static("rust"));
    eprintln!("native_api route=/api/v2/demo-roll runtime=rust status=200");
    response
}

/// Serve simple startup metrics without requiring database or auth state.
async fn native_metrics(method: Method, OriginalUri(uri): OriginalUri) -> Response {
    let path = uri.path().to_owned();
    let mut response = comicpile_roll_service::metrics::get_metrics()
        .await
        .into_response();
    response
        .headers_mut()
        .insert("x-comicpile-api-runtime", HeaderValue::from_static("rust"));
    if method == Method::GET {
        eprintln!("native_api route={} runtime=rust status=200", path);
    }
    response
}

static ROLL_STATE: OnceLock<Result<Arc<AppState>, &'static str>> = OnceLock::new();

#[cfg(test)]
tokio::task_local! {
    static TEST_ROLL_STATE: Arc<AppState>;
}

/// JSON subscriber for Vercel logs. `try_init` keeps isolate reuse and tests
/// from failing when startup runs more than once.
fn init_tracing() {
    // Production panic hooks otherwise print sensitive payloads before catch_unwind.
    #[cfg(not(test))]
    comicpile_roll_service::install_sanitized_panic_hook();
    comicpile_roll_service::metrics::record_startup_start();
    let directive = std::env::var("RUST_ROLL_LOG").unwrap_or_else(|_| "info".into());
    let filter = tracing_subscriber::EnvFilter::try_new(directive)
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .json()
        .with_env_filter(filter)
        .try_init();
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

fn resolve_roll_state() -> Result<Arc<AppState>, &'static str> {
    #[cfg(test)]
    if let Ok(state) = TEST_ROLL_STATE.try_with(Clone::clone) {
        return Ok(state);
    }
    ROLL_STATE
        .get_or_init(|| {
            Config::from_vercel_env()
                .and_then(AppState::new)
                .map(Arc::new)
                .map_err(|err| {
                    // ConfigError is a static, credential-free message.
                    eprintln!("native_api initialisation failed: {err}");
                    err.0
                })
        })
        .clone()
}

async fn native_dispatch(request: Request) -> Response {
    init_tracing();
    // Log only the fixed ingress path, status and elapsed time. Never log query,
    // authorization headers, response JSON or other user data.
    let ingress_path = request.uri().path().to_owned();
    let started = std::time::Instant::now();
    // Cold-start the native Roll pool only for authenticated traffic.
    // Keep health independent of DB secrets and failures.
    let request = prepare_inner_request(request);
    let mut result = match resolve_roll_state() {
        Ok(state) => {
            let mut router = roll_router(state);
            match router.call(request).await {
                Ok(response) => response,
                Err(never) => match never {},
            }
        }
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"detail": "Native Roll unavailable"})),
        )
            .into_response(),
    };
    result
        .headers_mut()
        .insert("x-comicpile-api-runtime", HeaderValue::from_static("rust"));
    eprintln!(
        "native_api route={} runtime=rust status={} elapsed_ms={}",
        ingress_path,
        result.status().as_u16(),
        started.elapsed().as_millis()
    );
    result
}

/// Vercel's stock layer drops the per-invocation runtime state, which owns the
/// `wait_until` tracker. Background auth work (password-recovery email) is only
/// guaranteed to finish when it is registered there, so this service forwards
/// that state into every request as a [`BackgroundTasks`] extension before
/// dispatching to the router.
#[derive(Clone)]
struct NativeVercelService {
    router: Router,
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

/// Unknown API paths must terminate in Rust without initializing Python or Neon.
async fn native_not_found() -> Response {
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

fn app() -> Router {
    let router = Router::new()
        .route("/api/v2/health", get(native_health))
        .route("/api/metrics", get(native_metrics))
        // #5958: the v1 mapping preview/commit and plan-projection aliases are
        // retired; only the AIP-136 v2 custom methods remain mounted.
        // #5715: the Vercel entry has its own route table. Without a matching
        // catch-all the canonical custom method falls through to
        // native_not_found; axum requires a capture to own its whole segment.
        .route(
            "/api/v2/continuityPlans/{*custom_method}",
            post(native_dispatch),
        )
        .route("/api/v2/demo-roll", get(native_demo))
        // #5958: retired method pins matching the inner router. They overlap
        // the still-owned v1 thread paths, so an explicit native_not_found is
        // required for a 404 rather than a 405.
        // #4299: retired session-init POST; GET List owns the path, so pin a 404.
        .route("/api/v2/readingSessions", post(native_not_found))
        .route("/api/v1/threads/check-duplicates", post(native_not_found))
        .route("/api/v1/threads/groups:batch", post(native_not_found))
        // #5934: the retired reactivate writer overlaps the still-owned
        // POST /api/v1/threads/{thread_id} action dispatcher, so pin the
        // ingress to the Rust JSON 404 as well as the inner router.
        .route("/api/v1/threads/reactivate", post(native_not_found))
        .route("/api/v1/threads/{thread_id}", put(native_not_found))
        .route("/api/v1/threads/{thread_id}", delete(native_not_found))
        // #5972: the v1 thread detail read is retired but the POST action
        // dispatcher still owns this path; pin GET to the JSON 404.
        .route("/api/v1/threads/{thread_id}", get(native_not_found))
        // #6502: the v1 CBL comparison POST and reading-list candidate read are
        // retired. The canonical operations are POST /api/v2/cblSources:compare
        // (#6499) and GET /api/v2/reading-lists/{list_id}/cblCandidates (#6500).
        // The compare POST overlaps the still-owned
        // GET /api/v1/issue-identity/cbl-sources/{list_id} ingress route, so an
        // explicit JSON 404 pin is required instead of axum's 405 fallback.
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            post(native_not_found),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            get(native_not_found),
        );
    comicpile_roll_service::routes::ingress_all(router, native_dispatch)
        .fallback(native_not_found)
        .layer(axum::middleware::from_fn(
            comicpile_roll_service::http_cache::ingress_default,
        ))
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    init_tracing();
    let router = app();
    comicpile_roll_service::metrics::mark_startup_complete();
    vercel_runtime::run(NativeVercelService { router }).await
}

