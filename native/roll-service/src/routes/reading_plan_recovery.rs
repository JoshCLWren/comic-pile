//! Route registration for the `reading_plan_recovery` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/continuity-plans/{plan_id}/recovery",
            get(reading_plan_recovery::preview),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/recovery",
            post(reading_plan_recovery::relink),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/continuity-plans/{plan_id}/recovery",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/recovery",
            post(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::reading_plan_recovery::preview_documentation,
        crate::reading_plan_recovery::relink_documentation,
    ),
    components(schemas(
        crate::reading_plan_recovery::RecoveryStep,
        crate::reading_plan_recovery::RecoveryCandidate,
        crate::reading_plan_recovery::LinkedList,
        crate::reading_plan_recovery::PlanRecoveryPreview,
        crate::reading_plan_recovery::PlanRelinkRequest,
        crate::reading_plan_recovery::PlanRelinkResult,
    ))
)]
struct ReadingPlanRecoveryDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ReadingPlanRecoveryDoc as utoipa::OpenApi>::openapi()
}
