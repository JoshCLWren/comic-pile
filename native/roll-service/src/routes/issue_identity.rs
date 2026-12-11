//! Route registration for the `issue_identity` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // Issue Identity / CBL Adoption family (#4843).
        .route(
            "/api/v1/issue-identity/cbl-sources",
            get(issue_identity::discover_cbl_source_lists),
        )
        .route(
            "/api/v1/issue-identity/cbl-sources/{list_id}",
            get(issue_identity::get_cbl_source_list),
        )
        .route(
            "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{comicvine_issue_id}",
            get(issue_identity::find_cbl_sources_by_comicvine_issue),
        )
        // #6502: the v1 CBL source comparison POST and the v1 reading-list
        // candidate read were retired here; they remain only as explicit 404
        // tombstones in `retired_aliases`. The canonical operations are
        // POST /api/v2/cblSources:compare (#6499) and
        // GET /api/v2/reading-lists/{list_id}/cblCandidates (#6500).
        // #6506: all three v1 CBL preview/plan routes (adoption-preview,
        // adoption-plan, reading-graph-preview) were retired here; they remain
        // only as explicit 404 tombstones in `retired_aliases`. The canonical
        // operations are GET /api/v2/cblSources/{source_id}/adoptionPreview,
        // POST /api/v2/cblSources/{source_id}:planAdoption and
        // POST /api/v2/cblSources/{source_id}:previewReadingGraph (#6504).
        //
        // The remaining issue-identity registrations:
        .route(
            "/api/v2/reading-lists/{list_id}/adoption-commits",
            post(issue_cover::cbl_adoption_commit_with_cover),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/adoption-commits",
            post(issue_cover::cbl_targeted_adoption_commit_with_cover),
        )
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
        .route(
            "/api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/adoption-commits",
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
        // #6506: the three v1 CBL preview/plan routes (adoption-preview,
        // adoption-plan, reading-graph-preview) are also retired from this
        // ingress allowlist; they are pinned to the Rust JSON 404 in
        // `api/native_api.rs` alongside their `retired_aliases` tombstones.
        //
        // The remaining issue-identity ingress registrations:
}
