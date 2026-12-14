//! Shared ingress-router construction for the service-tree ingress tests.
//!
//! `app()` builds the production ingress (`comicpile_roll_service::ingress`)
//! exactly as the deployed `api/native_api.rs` shim does. Database-backed
//! tests scope a real [`AppState`] through [`TEST_ROLL_STATE`]; database-free
//! tests get a cached dummy state whose pool is never connected (auth rejects
//! before any checkout, and health/metrics/demo bypass dispatch entirely).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::Router;
use comicpile_roll_service::{config::Config, ingress::ingress_app, ingress::BuildInfo, AppState};
use std::sync::{Arc, OnceLock};

tokio::task_local! {
    pub static TEST_ROLL_STATE: Arc<AppState>;
}

/// Build identity supplied to the ingress health probe in tests.
pub fn test_build_info() -> BuildInfo {
    BuildInfo {
        revision: "0123456789abcdef0123456789abcdef01234567",
        compiler: "rustc 1.88.0 (test)",
        lock_sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        package: env!("CARGO_PKG_NAME"),
        version: env!("CARGO_PKG_VERSION"),
    }
}

static DUMMY_STATE: OnceLock<Arc<AppState>> = OnceLock::new();

fn dummy_state() -> Arc<AppState> {
    DUMMY_STATE
        .get_or_init(|| {
            Arc::new(
                AppState::new(
                    Config::from_lookup(|key| match key {
                        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
                        "RUST_ROLL_JWT_SECRET" => Some("synthetic-ingress-secret".into()),
                        "RUST_ROLL_POOL_SIZE" => Some("2".into()),
                        _ => None,
                    })
                    .expect("ingress test config"),
                )
                .expect("ingress test state"),
            )
        })
        .clone()
}

/// The production ingress router, using the scoped test state when a
/// database-backed test installed one, otherwise the dummy state.
pub fn app() -> Router {
    let state = TEST_ROLL_STATE
        .try_with(Clone::clone)
        .unwrap_or_else(|_| dummy_state());
    ingress_app(state, test_build_info())
}
