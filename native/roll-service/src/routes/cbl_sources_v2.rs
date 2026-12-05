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
        // #5714: the GET singleton is a standard resource sub-read; the two
        // AIP-136 custom methods share the resource POST route because matchit
        // rejects `{source_id}:{action}` in one segment. The handler dispatches
        // on the colon suffix, mirroring `POST /api/v2/threads/{thread_id}:*`.
        .route(
            "/api/v2/cblSources/{source_id}",
            get(cbl_sources_v2::get_cbl_source)
                .post(cbl_sources_v2::adoption::post_cbl_source_v2_action),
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
        // #5714: POST is merged on the resource path so the colon-suffixed
        // custom methods reach the dispatcher instead of the JSON 404 fallback.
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
