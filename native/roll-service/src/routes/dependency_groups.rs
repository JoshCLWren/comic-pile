//! Route registration for the `dependency_groups` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the retired `groups:batch` URL is pinned to an explicit 404
        // with the other retired method pins below. It dispatches no
        // application logic; v2 is the membership authority.
        .route(
            "/api/v2/threads/{thread_id}/reading-order-group-memberships",
            get(dependency_groups::list_thread_groups),
        )
        // #5710: the v2 collection is the single reading-order-group CRUD
        // authority. The retired v1 list/Get/PATCH/DELETE/detail paths are no
        // longer mounted and terminate at the Rust JSON 404 fallback.
        .route(
            "/api/v2/readingOrderGroups",
            get(dependency_groups::list_groups_v2),
        )
        .route(
            "/api/v2/readingOrderGroups",
            post(dependency_groups::create_group_v2),
        )
        .route(
            "/api/v2/readingOrderGroups/{group_id}",
            get(dependency_groups::get_group_v2),
        )
        .route(
            "/api/v2/readingOrderGroups/{group_id}",
            patch(dependency_groups::update_group_v2),
        )
        .route(
            "/api/v2/readingOrderGroups/{group_id}",
            delete(dependency_groups::delete_group_v2),
        )
        .route(
            "/api/v2/reading-order-groups/{group_id}/reading-plans",
            get(dependency_groups::list_crossover_plans),
        )
        .route(
            "/api/v2/reading-order-groups/{group_id}/members",
            post(dependency_groups::add_member),
        )
        .route(
            "/api/v2/reading-order-groups/{group_id}/issue-ranges",
            post(dependency_groups::add_issue_range),
        )
        .route(
            "/api/v2/reading-order-groups/{group_id}/members/{member_id}",
            delete(dependency_groups::remove_member),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #5710: the v2 collection is the only group CRUD authority at the
        // Vercel ingress. Retired v1 list/Get/PATCH/DELETE/detail routes fall
        // through to the Rust JSON 404 instead of reaching any handler.
        .route("/api/v2/readingOrderGroups", get(native_dispatch.clone()))
        .route("/api/v2/readingOrderGroups", post(native_dispatch.clone()))
        .route(
            "/api/v2/readingOrderGroups/{group_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/readingOrderGroups/{group_id}",
            patch(native_dispatch.clone()),
        )
        .route(
            "/api/v2/readingOrderGroups/{group_id}",
            delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-order-groups/{group_id}/reading-plans",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-order-groups/{group_id}/members",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-order-groups/{group_id}/issue-ranges",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-order-groups/{group_id}/members/{member_id}",
            delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/threads/{thread_id}/reading-order-group-memberships",
            get(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::dependency_groups::dependency_groups_v2_openapi();
    doc = doc.merge_from(crate::dependency_groups::reading_order_groups_v2_openapi());
    doc
}
