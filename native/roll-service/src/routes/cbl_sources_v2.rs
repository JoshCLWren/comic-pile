//! Route registration for the canonical `cbl_sources_v2` family (#5712).
//!
//! One AIP-122 List collection serves discovery and folder browse, one standard
//! Get serves read-only detail, and one occurrence List serves exact Comic Vine
//! issue lookup. The inner router (`mount`) and the Vercel ingress allowlist
//! (`ingress`) live together so adding a route touches only this file.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/cblSources", get(cbl_sources_v2::list_cbl_sources))
        .route(
            "/api/v2/cblSources/{source_id}",
            // AIP-136 custom methods (`{source_id}:planAdoption`,
            // `{source_id}:previewReadingGraph`) share this segment, so they
            // dispatch from the POST method rather than a competing
            // `{source_action}` parameter that axum 0.8 rejects as a duplicate
            // route pattern.
            get(cbl_sources_v2::get_cbl_source)
                .post(cbl_sources_v2::adoption::dispatch_source_action),
        )
        .route(
            "/api/v2/cblSources/{source_id}/adoptionPreview",
            get(cbl_sources_v2::adoption::get_adoption_preview),
        )
        .route(
            "/api/v2/cblOccurrences",
            get(cbl_sources_v2::list_cbl_occurrences),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/cblSources", get(native_dispatch.clone()))
        .route(
            "/api/v2/cblSources/{source_id}",
            get(native_dispatch.clone()).post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/cblSources/{source_id}/adoptionPreview",
            get(native_dispatch.clone()),
        )
        .route("/api/v2/cblOccurrences", get(native_dispatch.clone()))
}
