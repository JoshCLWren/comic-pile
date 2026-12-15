//! Route registration for the canonical `cbl_sources_v2` family (#5712, #6503, #6504).
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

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
            "/api/v2/cblOccurrences",
            get(cbl_sources_v2::list_cbl_occurrences),
        )
        .route(
            "/api/v2/cblSources:compare",
            post(cbl_sources_v2::compare_cbl_sources),
        )
        // #6946: the caller's existing Reading Lists related to one source.
        .merge(
            cbl_source_relationships::contract_routes()
                .split_for_parts()
                .0,
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    let mut doc = crate::cbl_sources_v2::openapi::CblSourcesApi::openapi();
    // #6946: the caller's existing Reading Lists related to one source.
    doc = doc.merge_from(crate::cbl_source_relationships::contract_routes().into_openapi());
    doc
}
