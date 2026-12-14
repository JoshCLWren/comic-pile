//! Route registration for the `continuity_plans` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the legacy continuity-rule family has no v2 successor and is
        // retired; continuity plans and their dependencies remain on v2.
        // Continuity plans v1 routes (cutover from Python)
        .route(
            "/api/v2/continuity-plans/",
            get(continuity_plans::list_continuity_plans),
        )
        .route(
            "/api/v2/continuity-plans/",
            post(continuity_plans::create_continuity_plan),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}",
            get(continuity_plans::get_continuity_plan),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}",
            put(continuity_plans::update_continuity_plan),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}",
            delete(continuity_plans::delete_continuity_plan),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/membership",
            get(continuity_plans::get_continuity_plan_membership),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/dependencies/{dependency_id}",
            post(continuity_plans::link_plan_dependency_edge),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/dependencies/{dependency_id}",
            delete(continuity_plans::unlink_plan_dependency_edge),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/reading-orders/project",
            post(continuity_plans::confirm_plan_projection),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/release-sources/",
            get(continuity_plans::list_release_sources),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/release-sources/reader",
            get(continuity_plans::list_release_sources_for_reader),
        )
        .route(
            "/api/v2/continuity-plans/release-sources/",
            post(continuity_plans::create_release_source),
        )
        .route(
            "/api/v2/continuity-plans/release-sources/{source_id}",
            patch(continuity_plans::update_release_source),
        )
        .route(
            "/api/v2/continuity-plans/release-sources/{source_id}",
            delete(continuity_plans::delete_release_source),
        )
        .route(
            "/api/v2/continuity-plans/from-reading-order",
            post(continuity_plans::adopt_reading_order),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #5958: the legacy continuity-rule family has no v2 successor and is
        // retired at both routers.
        .route(
            "/api/v2/continuity-plans/",
            get(native_dispatch.clone()).post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/from-reading-order",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/release-sources/",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/release-sources/{source_id}",
            patch(native_dispatch.clone()).delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}",
            get(native_dispatch.clone())
                .put(native_dispatch.clone())
                .delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/membership",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/dependencies/{dependency_id}",
            post(native_dispatch.clone()).delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/reading-orders/project",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/release-sources/",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/release-sources/reader",
            get(native_dispatch.clone()),
        )
}
