//! Route registration for the `issue_read_state` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/issues/{issue_id}/read-markers",
            post(native_dispatch.clone()).delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/issues/{issue_id}/position",
            put(native_dispatch.clone()),
        )
        .route("/api/v2/issue-read-markers", post(native_dispatch.clone()))
        .route(
            "/api/v2/issue-read-marker-removals",
            post(native_dispatch.clone()),
        )
        // The inner router exposes these operation handlers, but without the
        // matching outer routes the Vercel entry's fallback returns a Rust JSON
        // 404 before the handler ever runs (#4655 review F1).
        .route(
            "/api/v2/issue-read-operations/{operation_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/issue-read-operations/{operation_id}/undo",
            post(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let doc = crate::issue_read_state::IssueReadStateApi::openapi();
    doc
}
