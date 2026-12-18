//! Route registration for the canonical `cbl_sources_v2` family (#5712, #6503, #6504).
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #6760: the source list, detail, occurrence, compare and colon
        // custom-method operations are registered from their annotated
        // handlers so the served routes and the published contract are one
        // declaration.
        .merge(cbl_sources_v2::plan_preview::contract_routes().split_for_parts().0)
        // #6760: the adoption preview is mounted from its annotated handler.
        .merge(
            issue_identity_adoption_preview::contract_routes()
                .split_for_parts()
                .0,
        )
        // #6946: the caller's existing Reading Lists related to one source.
        .merge(
            cbl_source_relationships::contract_routes()
                .split_for_parts()
                .0,
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    cbl_sources_v2::plan_preview::contract_routes()
        .into_openapi()
        // #6760: the adoption preview contract is published from its handler.
        .merge_from(issue_identity_adoption_preview::contract_routes().into_openapi())
        // #6946: the mounted CBL-source Reading List relationship contract.
        .merge_from(cbl_source_relationships::contract_routes().into_openapi())
}
