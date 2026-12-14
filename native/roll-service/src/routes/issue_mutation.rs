//! Route registration for the `issue_mutation` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6742: destructive issue delete is retired (it erased the issue with its
    // position in every plan), so `DELETE /api/v2/issues/{issue_id}` is not
    // registered and the router answers 405 before any writer runs.
    router
        .route(
            "/api/v2/threads/{thread_id}/issues",
            post(issue_mutation::create_issues).get(issue_read::list_thread_issues),
        )
        .route(
            "/api/v2/threads/{thread_id}/issues/preview",
            post(issue_mutation::preview_issue_create),
        )
        .route(
            "/api/v2/threads/{thread_id}/issues/structure-preview",
            post(issue_mutation::preview_issue_structure),
        )
        .route(
            "/api/v2/threads/{thread_id}/issue-order",
            put(issue_mutation::reorder_issues),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/threads/{thread_id}/issues",
            post(native_dispatch.clone()),
        )
        // Canonical v2 issue collection and creator-credit reads (#5706).
        // The Vercel entry keeps its own route table: without matching
        // entries here the fallback returns the Rust JSON 404 before the
        // dispatched handler runs.
        .route(
            "/api/v2/threads/{thread_id}/issues",
            get(native_dispatch.clone()),
        )
        // Edit Series previews (#5863). The inner router registers these
        // handlers, but the Vercel entry owns a separate route table: without
        // matching routes here the fallback returns the Rust JSON 404
        // ("Not Found") before the preview handler runs, so no new issue can
        // be previewed or added. Keep this table in sync with the inner
        // comicpile_roll_service::router() routes.
        .route(
            "/api/v2/threads/{thread_id}/issues/preview",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/threads/{thread_id}/issues/structure-preview",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/threads/{thread_id}/issue-order",
            put(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::issue_mutation::create_issues_documentation,
        crate::issue_mutation::issue_order_documentation,
        crate::issue_mutation::preview_issue_create_documentation,
        crate::issue_mutation::preview_issue_structure_documentation,
    ),
    components(schemas(
        crate::issue_mutation::CreateIssuesRequest,
        crate::issue_mutation::IssueMutationItem,
        crate::issue_mutation::IssueListResponse,
        crate::issue_mutation::IssueOrderRequest,
        crate::issue_mutation::PreviewIssuesRequest,
        crate::issue_mutation::PreviewIssueItem,
        crate::issue_mutation::IssueEditPreviewOutcome,
        crate::issue_mutation::IssueEditPreviewResponse,
        crate::issue_mutation::IssueEditAliasOffer,
        crate::issue_mutation::IssuePlacementStrategy,
    ))
)]
struct IssueMutationDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <IssueMutationDoc as utoipa::OpenApi>::openapi()
}
