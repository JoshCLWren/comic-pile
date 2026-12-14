//! Route registration for the `issue_read` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/issues/{issue_id}", get(issue_read::get_issue))
        .route(
            "/api/v2/issues/{issue_id}/dependencies",
            get(issue_read::get_issue_dependencies),
        )
        .route(
            "/api/v2/threads/{thread_id}/issueDependencies",
            get(issue_read::get_thread_issue_dependencies),
        )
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
#[openapi(
    paths(
        crate::issue_read::get_issue_documentation,
        crate::issue_read::get_issue_dependencies_documentation,
        crate::issue_read::get_thread_issue_dependencies_documentation,
        crate::issue_read::list_thread_issues_documentation,
        crate::issue_read::list_thread_issues_v2_documentation,
    ),
    components(schemas(
        crate::issue_read::IssueDependencyEdge,
        crate::issue_read::IssueDependenciesResponse,
        crate::issue_read::ThreadIssueDependenciesResponse,
        crate::issue_read::ThreadIssueListResponse,
        crate::issue_read::IssueDetailResponse,
    ))
)]
struct IssueReadDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <IssueReadDoc as utoipa::OpenApi>::openapi()
}
