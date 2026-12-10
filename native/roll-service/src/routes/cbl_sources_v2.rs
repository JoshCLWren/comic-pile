<<<<<<< HEAD
//! Route registration for the canonical `cbl_sources_v2` family (#5712, #6503).
=======
//! Route registration for the canonical `cbl_sources_v2` family (#5712, #6503, #6504).
>>>>>>> origin/main
//!
//! One AIP-122 List collection serves discovery and folder browse, one standard
//! Get serves read-only detail, one occurrence List serves exact Comic Vine
//! issue lookup, and the read-only adoption preview singleton reports what a
<<<<<<< HEAD
//! shared CBL source would adopt for the current reader. The inner router
//! (`mount`) and the Vercel ingress allowlist (`ingress`) live together so
=======
//! shared CBL source would adopt for the current reader. Two AIP-136 custom
//! methods calculate an adoption plan and prospective reading graph without
//! writing. The inner router (`mount`) and Vercel ingress allowlist (`ingress`)
//! live together so
>>>>>>> origin/main
//! adding a route touches only this file.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/cblSources", get(cbl_sources_v2::list_cbl_sources))
        .route(
            "/api/v2/cblSources/{source_id}",
            get(cbl_sources_v2::get_cbl_source).post(cbl_sources_v2::post_cbl_source_action),
        )
        .route(
            "/api/v2/cblSources/{source_id}/adoptionPreview",
            get(issue_identity_adoption_preview::api_cbl_adoption_preview_handler),
        )
        .route(
            "/api/v2/cblSources/{source_id}/adoptionPreview",
            get(issue_identity_adoption_preview::api_cbl_adoption_preview_handler),
        )
        .route(
            "/api/v2/cblOccurrences",
            get(cbl_sources_v2::list_cbl_occurrences),
        )
        .route(
            "/api/v2/cblSources:compare",
            post(cbl_sources_v2::compare_cbl_sources),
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
        .route(
            "/api/v2/cblSources/{source_id}/adoptionPreview",
            get(native_dispatch.clone()),
        )
        .route("/api/v2/cblOccurrences", get(native_dispatch.clone()))
        .route("/api/v2/cblSources:compare", post(native_dispatch.clone()))
}
