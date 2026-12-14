//! Route registration for the `reading_plan_reader` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route(
        "/api/v2/continuity-plans/{plan_id}/reader",
        get(reading_plan_reader::read),
    )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/continuity-plans/{plan_id}/reader",
        get(native_dispatch.clone()),
    )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::reading_plan_reader::read_documentation,),
    components(schemas(
        crate::reading_plan_reader::PlanReaderBlocker,
        crate::reading_plan_reader::PlanReaderIssue,
        crate::reading_plan_reader::PlanReaderLane,
        crate::reading_plan_reader::PlanReaderProgress,
        crate::reading_plan_reader::PlanReaderSource,
        crate::reading_plan_reader::PlanReleaseSourceStatus,
        crate::reading_plan_reader::PlanReleaseCandidate,
        crate::reading_plan_reader::PlanReaderResponse,
    ))
)]
struct ReadingPlanReaderDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ReadingPlanReaderDoc as utoipa::OpenApi>::openapi()
}
