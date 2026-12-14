//! Route registration for the `factory_github_runs` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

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
