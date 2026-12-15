//! Route registration for the `issue_read_state` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/issues/{issue_id}/read-markers",
            post(issue_read_state::create_read_marker).delete(issue_read_state::delete_read_marker),
        )
        .route(
            "/api/v2/issues/{issue_id}/position",
            put(issue_read_state::put_issue_position),
        )
        .route(
            "/api/v2/issue-read-markers",
            post(issue_read_state::create_read_markers),
        )
        .route(
            "/api/v2/issue-read-marker-removals",
            post(issue_read_state::remove_read_markers),
        )
        .route(
            "/api/v2/issue-read-operations/{operation_id}",
            get(issue_read_state::get_issue_read_operation),
        )
        .route(
            "/api/v2/issue-read-operations/{operation_id}/undo",
            post(issue_read_state::undo_issue_read_operation),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    crate::issue_read_state::IssueReadStateApi::openapi()
}
