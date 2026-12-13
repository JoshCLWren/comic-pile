//! Route registration for the `tags` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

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
