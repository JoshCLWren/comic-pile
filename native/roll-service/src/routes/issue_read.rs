//! Route registration for the `issue_read` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // Also serves `GET /api/v2/threads/{thread_id}/issues`; the create on that
    // path is registered by the `issue_mutation` family (#6757).
    router.merge(issue_read::contract_routes().split_for_parts().0)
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
