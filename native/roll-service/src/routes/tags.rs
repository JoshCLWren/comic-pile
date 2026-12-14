//! Route registration for the `tags` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/tags", get(tags::list_tags))
        .route("/api/v2/tags", post(tags::create_tag))
        .route(
            "/api/v2/tags/effective/issues/{issue_id}",
            get(tags::effective_for_issue),
        )
        .route(
            "/api/v2/tags/effective/plans/{plan_id}",
            get(tags::effective_for_plan),
        )
        .route(
            "/api/v2/tags/effective/threads/{thread_id}",
            get(tags::effective_for_thread),
        )
        .route(
            "/api/v2/tags/effective/threads/{thread_id}/issues",
            get(tags::thread_issues_effective),
        )
        .route("/api/v2/tags/{tag_id}", get(tags::get_tag))
        .route("/api/v2/tags/{tag_id}", patch(tags::update_tag))
        .route("/api/v2/tags/{tag_id}", delete(tags::delete_tag))
        .route("/api/v2/tags/{tag_id}/usage", get(tags::get_tag_usage))
        .route("/api/v2/tags/{tag_id}/assignments", post(tags::assign_tag))
        .route(
            "/api/v2/tags/{tag_id}/assignments/{target_type}/{target_id}",
            delete(tags::unassign_tag),
        )
        .route(
            "/api/v2/tags/{tag_id}/assignment-batches",
            post(tags::bulk_assign_tag),
        )
        .route(
            "/api/v2/tags/{tag_id}/unassignment-batches",
            post(tags::bulk_unassign_tag),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/tags", get(native_dispatch.clone()))
        .route("/api/v2/tags", post(native_dispatch.clone()))
        .route(
            "/api/v2/tags/effective/issues/{issue_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/effective/plans/{plan_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/effective/threads/{thread_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/effective/threads/{thread_id}/issues",
            get(native_dispatch.clone()),
        )
        .route("/api/v2/tags/{tag_id}", get(native_dispatch.clone()))
        .route("/api/v2/tags/{tag_id}", patch(native_dispatch.clone()))
        .route("/api/v2/tags/{tag_id}", delete(native_dispatch.clone()))
        .route("/api/v2/tags/{tag_id}/usage", get(native_dispatch.clone()))
        .route(
            "/api/v2/tags/{tag_id}/assignments",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/{tag_id}/assignments/{target_type}/{target_id}",
            delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/{tag_id}/assignment-batches",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/{tag_id}/unassignment-batches",
            post(native_dispatch.clone()),
        )
}
