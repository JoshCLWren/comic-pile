//! Route registration for the `factory_github_oauth` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #5958: /api/v1/metrics was an unregistered legacy alias; the
        // documented operational exemption is the bare /api/metrics only.
        .route("/api/v2/factory/github/start", get(native_dispatch.clone()))
        .route(
            "/api/v2/factory/github/callback",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/factory/github/session",
            get(native_dispatch.clone()).options(native_dispatch.clone()),
        )
        .route(
            "/api/v2/factory/github/dispatch",
            post(native_dispatch.clone()).options(native_dispatch.clone()),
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
