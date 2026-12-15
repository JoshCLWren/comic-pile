//! Route registration for the `issue_identity` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // Issue Identity / CBL Adoption family (#4843): the three CBL source
        // reads mount from their annotated handlers (#6761).
        .merge(issue_identity::contract_routes().split_for_parts().0)
        // #6502: the v1 CBL source comparison POST and the v1 reading-list
        // candidate read were retired here; they remain only as explicit 404
        // tombstones in `retired_aliases`. The canonical operations are
        // POST /api/v2/cblSources:compare (#6499) and
        // GET /api/v2/reading-lists/{list_id}/cblCandidates (#6500).
        //
        // The v2 adoption commit mounts from its annotated handler too.
        .merge(issue_cover::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/reading-lists/{list_id}/adoption-commits",
            post(native_dispatch.clone()),
        )
        // #5958: the v1 issue-comicvine alias is retired; the v2 scoped read
        // is registered above.
        .route(
            "/api/v1/issue-identity/cbl-sources",
            get(native_dispatch.clone()),
        )
        // Issue Identity / CBL Adoption ingress (#5484). These native-rust
        // paths are registered explicitly in this Vercel entry alongside the
        // discover/browse/folders/adoption-preview siblings, so source detail
        // and adoption commit reach the dispatched handler instead of falling
        // through to native_not_found's 404. Keep this route table in sync
        // with the inner comicpile_roll_service::router() table.
        .route(
            "/api/v1/issue-identity/cbl-sources/{list_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{comicvine_issue_id}",
            get(native_dispatch.clone()),
        )
    // #6502: the v1 compare POST and reading-list candidate read were retired
    // from this ingress allowlist; the canonical v2 custom method and
    // collection are mounted by the cbl_sources_v2 / cbl_candidates_v2
    // families, and both v1 paths are pinned to the Rust JSON 404 in
    // `api/native_api.rs`.
    //
    // The remaining issue-identity ingress registrations:
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(
    crate::issue_identity::CommitSeriesDecision,
    crate::issue_identity::CommitEntryOverride,
    crate::issue_identity::CblAdoptionCommitRequest,
    crate::issue_identity::CblAdoptionCommitResponseWire,
)))]
struct IssueIdentityDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6761, landed on main as #6983): the v2
    // adoption commit registers from its served handler in `issue_cover`;
    // the three v1 CBL source reads stay same-path-only (see
    // `same_path_openapi`), so they are not part of this v2 document.
    let mut doc = crate::issue_cover::contract_routes().into_openapi();
    doc = doc.merge_from(<IssueIdentityDoc as utoipa::OpenApi>::openapi());
    doc
}
