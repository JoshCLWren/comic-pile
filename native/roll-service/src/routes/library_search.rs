//! Route registration for the `library_search` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #5959: read-only discovery. Neither operation writes eligibility,
    // so browsing facets and filters can never change Roll output.
    router.merge(library_search::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/library/facets", get(native_dispatch.clone()))
        .route("/api/v2/library/issueMatches", get(native_dispatch.clone()))
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::library_search::contract_routes().into_openapi()
}
