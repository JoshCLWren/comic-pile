//! Route registration for the `issue_identity` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #6506: the v1 CBL adoption-preview was retired here; it remains only
        // as an explicit 404 tombstone. The canonical operations are
        // GET /api/v2/cblSources/{source_id}/adoptionPreview,
        // POST /api/v2/cblSources/{source_id}:planAdoption,
        // POST /api/v2/cblSources/{source_id}:previewReadingGraph (#6504).
        //
        // The remaining issue-identity registrations:
        .route(
            "/api/v1/issue-identity/cbl/{list_id}/adoption-plan",
            post(issue_identity::cbl_adoption_plan),
        )
        // #6506: the v1 adoption-preview route is retired; it is handled as a
        // 404 tombstone below in the ingress allowlist instead.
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
        //
        // #6506: the v1 issue-identity/cbl-sources routes are retired from this
        // ingress allowlist; they are pinned to the Rust JSON 404 below.
        //
        // The remaining issue-identity ingress registrations:
        .route(
            "/api/v1/issue-identity/cbl/{list_id}/adoption-plan",
            post(native_dispatch.clone()),
        )
        // #6506: v1 adoption-preview tombstone; returns 404 until the frontend
        // is fully on v2.
        .route(
            "/api/v1/issue-identity/cbl/{list_id}/adoption-preview",
            get(native_dispatch.clone()),
        )
}
