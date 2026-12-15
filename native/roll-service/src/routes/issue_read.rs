//! Route registration for the `issue_read` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // Also serves `GET /api/v2/threads/{thread_id}/issues`; the create on that
    // path is registered by the `issue_mutation` family (#6757).
    router.merge(issue_read::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #6742: issue delete is retired, so only PATCH (rating/read state)
        // stays on this ingress entry and DELETE answers 405.
        .route("/api/v2/issues/{issue_id}", patch(native_dispatch.clone()))
        .route("/api/v2/issues/{issue_id}", get(native_dispatch.clone()))
        .route(
            "/api/v2/issues/{issue_id}/dependencies",
            get(native_dispatch.clone()),
        )
        // #5958: the release-writer v1 aliases are retired; release writing is
        // owned by the release-writer workflow, not a public API alias.
        .route(
            "/api/v2/threads/{thread_id}/issueDependencies",
            get(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(
    crate::issue_read::IssueDependencyEdge,
    crate::issue_read::IssueDependenciesResponse,
    crate::issue_read::ThreadIssueDependenciesResponse,
    crate::issue_read::ThreadIssueListResponse,
    crate::issue_read::IssueDetailResponse,
)))]
struct IssueReadDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::issue_read::contract_routes()
        .into_openapi()
        .merge_from(<IssueReadDoc as utoipa::OpenApi>::openapi())
}
