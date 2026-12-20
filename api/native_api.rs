//! Vercel's native Rust ingress for the Roll endpoint cutover.
//! The health probe never reads database configuration.
//!
//! This file is only the dispatch shim: it resolves process state from the
//! Vercel environment (lazily, only for dispatched traffic) and hands every
//! request to the service-owned ingress router in
//! `comicpile_roll_service::ingress`. Ingress route registration and health,
//! metrics, demo and retired-route handlers live with the service code they
//! exercise, and their tests live in `native/roll-service/tests/`; adding an
//! ingress test for a service never touches this file.

use axum::{
    extract::Request,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json, Router,
};
use comicpile_roll_service::{config::Config, ingress::NativeVercelService, metrics, AppState};
use std::sync::{Arc, OnceLock};
use vercel_runtime::Error;

static ROLL_STATE: OnceLock<Result<Arc<AppState>, &'static str>> = OnceLock::new();
/// The application router is process-constant: it depends only on the state.
/// Rebuilding it per request repeated every route family's Utoipa registration
/// (64 `contract_routes().split_for_parts()` calls) for no benefit (#7495).
static ROLL_ROUTER: OnceLock<Router> = OnceLock::new();

/// JSON subscriber for Vercel logs. `try_init` keeps isolate reuse and tests
/// from failing when startup runs more than once.
fn init_tracing() {
    // Production panic hooks otherwise print sensitive payloads before catch_unwind.
    comicpile_roll_service::install_sanitized_panic_hook();
    metrics::record_startup_start();
    let directive = std::env::var("RUST_ROLL_LOG").unwrap_or_else(|_| "info".into());
    let filter = tracing_subscriber::EnvFilter::try_new(directive)
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .json()
        .with_env_filter(filter)
        .try_init();
}

fn resolve_roll_state() -> Result<Arc<AppState>, &'static str> {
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
    let mut result = match resolve_roll_state() {
        Ok(state) => {
            let router = ROLL_ROUTER.get_or_init(|| {
                let started = std::time::Instant::now();
                let router = comicpile_roll_service::router(state);
                tracing::info!(
                    operation = "native_api.router",
                    elapsed_us = started.elapsed().as_micros() as u64,
                    "inner router built"
                );
                router
            });
            comicpile_roll_service::ingress::dispatch_router(router.clone(), request).await
        }
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"detail": "Native Roll unavailable"})),
        )
            .into_response(),
    };
    result.headers_mut().insert(
        "x-comicpile-api-runtime",
        axum::http::HeaderValue::from_static("rust"),
    );
    eprintln!(
        "native_api route={} runtime=rust status={} elapsed_ms={}",
        ingress_path,
        result.status().as_u16(),
        started.elapsed().as_millis()
    );
    result
}

fn app() -> Router {
    comicpile_roll_service::ingress::ingress_app_with_dispatch(
        comicpile_roll_service::ingress::BuildInfo {
            revision: env!("COMICPILE_SOURCE_REVISION"),
            compiler: env!("COMICPILE_COMPILER"),
            lock_sha256: env!("COMICPILE_LOCK_SHA256"),
            package: env!("CARGO_PKG_NAME"),
            version: env!("CARGO_PKG_VERSION"),
        },
        native_dispatch,
    )
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    init_tracing();
    let router = app();
    metrics::mark_startup_complete();
    vercel_runtime::run(NativeVercelService::new(router)).await
}
