//! Route registration for the `library_search` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5959: read-only discovery. Neither operation writes eligibility,
        // so browsing facets and filters can never change Roll output.
        .route("/api/v2/library/facets", get(library_search::facets))
        .route("/api/v2/library/issueMatches", get(library_search::search))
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
    let doc = crate::library_search::LibrarySearchApi::openapi();
    doc
}
