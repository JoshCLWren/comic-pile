//! Route registration for the `continuity_plans` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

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

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::continuity_plans::list_documentation,
        crate::continuity_plans::create_documentation,
        crate::continuity_plans::get_documentation,
        crate::continuity_plans::update_documentation,
        crate::continuity_plans::delete_documentation,
        crate::continuity_plans::adopt_reading_order_documentation,
        crate::continuity_plans::membership_documentation,
        crate::continuity_plans::link_dependency_documentation,
        crate::continuity_plans::unlink_dependency_documentation,
        crate::continuity_plans::project_reading_order_documentation,
        crate::continuity_plans::release_source_create_documentation,
        crate::continuity_plans::release_source_list_documentation,
        crate::continuity_plans::release_source_list_reader_documentation,
        crate::continuity_plans::release_source_update_documentation,
        crate::continuity_plans::release_source_delete_documentation,
    ),
    components(schemas(
        crate::continuity_plans::ContinuityPlanLane,
        crate::continuity_plans::ContinuityPlanNode,
        crate::continuity_plans::ContinuityPlanWrite,
        crate::continuity_plans::ContinuityPlanResponse,
        crate::continuity_plans::ContinuityPlanListItem,
        crate::continuity_plans::ReadingOrderProjectionRequest,
        crate::continuity_plans::ReadingOrderProjectionEntry,
        crate::continuity_plans::ReadingOrderProjectionConflict,
        crate::continuity_plans::ReadingOrderProjectionPreview,
        crate::continuity_plans::ReadingOrderProjectionResult,
        crate::continuity_plans::ReadingOrderAdoptRequest,
        crate::continuity_plans::ReleaseSourceCreate,
        crate::continuity_plans::ReleaseSourceUpdate,
        crate::continuity_plans::ReleaseSourceResponse,
        crate::continuity_plans::ReadingPlanReleaseSourceStatus,
        crate::continuity_plans::ReadingPlanMemberIssue,
        crate::continuity_plans::ReadingPlanSourceSnapshot,
        crate::continuity_plans::ReadingPlanSourcePlacementView,
        crate::continuity_plans::ReadingPlanProgress,
        crate::continuity_plans::ReadingPlanMembershipResponse,
        crate::continuity_plans::ReadingPlanDependencyLink,
        crate::continuity_plans::ReadingPlanDependencyLinkRequest,
    ))
)]
struct ContinuityPlansDoc;

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::continuity_rules::list_documentation,
        crate::continuity_rules::create_documentation,
        crate::continuity_rules::get_documentation,
        crate::continuity_rules::update_documentation,
        crate::continuity_rules::delete_documentation,
    ),
    components(schemas(
        crate::continuity_rules::ContinuityRuleRequest,
        crate::continuity_rules::ContinuityRuleResponse,
        crate::continuity_rules::ConvergenceTarget,
    ))
)]
struct ContinuityRulesDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = <ContinuityPlansDoc as utoipa::OpenApi>::openapi();
    doc = doc.merge_from(<ContinuityRulesDoc as utoipa::OpenApi>::openapi());
    doc
}
