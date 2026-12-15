//! Route registration for the `factory_github_oauth` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/factory/github/start",
            get(factory_github_oauth::start),
        )
        .route(
            "/api/v2/factory/github/callback",
            get(factory_github_oauth::callback),
        )
        .route(
            "/api/v2/factory/github/session",
            get(factory_github_oauth::session).options(factory_github_oauth::options),
        )
        .route(
            "/api/v2/factory/github/dispatch",
            post(factory_github_oauth::dispatch).options(factory_github_oauth::options),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}

/// Mounted v2 paths owned here that intentionally stay out of the canonical v2
/// contract. Declared next to the handlers so this slice changes only its own
/// file; `build.rs` aggregates the declarations.
#[cfg(test)]
pub(crate) fn undocumented_v2_paths() -> &'static [&'static str] {
    &[
        "/api/v2/factory/github/start",
        "/api/v2/factory/github/callback",
        "/api/v2/factory/github/session",
        "/api/v2/factory/github/dispatch",
    ]
}
