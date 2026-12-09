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
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            post(issue_identity::compare_cbl_sources),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            get(issue_identity::find_cbl_candidates_for_reading_list),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/cblCandidates",
            get(issue_identity::find_v2_cbl_candidates_for_reading_list),
        )
        .route(
            "/api/v1/issue-identity/cbl/{list_id}/adoption-plan",
            post(issue_identity::cbl_adoption_plan),
        )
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
        // discover/browse/folders/adoption-preview siblings, so source detail,
        // list candidates and adoption commit reach the dispatched handler
        // instead of falling through to native_not_found's 404. Keep this
        // route table in sync with the inner
        // comicpile_roll_service::router() table.
        .route(
            "/api/v1/issue-identity/cbl-sources/{list_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{comicvine_issue_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/cblCandidates",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v1/issue-identity/cbl/{list_id}/adoption-plan",
            post(native_dispatch.clone()),
        )
}
