//! Route registration for the `factory_github_runs` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route(
        "/api/v2/factory/github/runs/{run_id}",
        get(factory_github_runs::run).options(factory_github_oauth::options),
    )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/factory/github/runs/{run_id}",
        get(native_dispatch.clone()).options(native_dispatch.clone()),
    )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}

/// Mounted v2 paths owned here that intentionally stay out of the canonical v2
/// contract. Declared next to the handler so this slice changes only its own
/// file; `build.rs` aggregates the declarations.
#[cfg(test)]
pub(crate) fn undocumented_v2_paths() -> &'static [&'static str] {
    &["/api/v2/factory/github/runs/{run_id}"]
}
