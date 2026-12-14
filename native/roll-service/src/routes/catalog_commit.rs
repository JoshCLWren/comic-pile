//! Route registration for the `catalog_commit` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #4549: the former /api/v1/auth/* and /api/auth/* aliases are retired.
        // Canonical /api/v2/auth/* is the only live auth surface; both routers
        // and the CSRF exemption list must stay in sync with this decision.
        .merge(catalog_commit::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/series-mapping-commits",
        post(native_dispatch.clone()),
    )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract: the handlers own their documentation,
    // so this family registers the same contract it mounts.
    crate::catalog_commit::contract_routes().into_openapi()
}
