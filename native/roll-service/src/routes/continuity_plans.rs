//! Route registration for the `continuity_plans` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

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
