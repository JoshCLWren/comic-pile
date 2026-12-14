//! Route registration for the `continuity_plans_project_preview` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5715: matchit (axum 0.8) requires a capture to own
        // its whole segment, so the mounted pattern captures the final segment
        // and the handler dispatches on the exact `:previewReadingOrderProjection`
        // suffix. The wire URL and published contract stay canonical.
        .route(
            "/api/v2/continuityPlans/{*custom_method}",
            post(continuity_plans_project_preview::preview_reading_order_projection_v2),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::continuity_plans_project_preview::preview_reading_order_projection_v2_documentation,
    ),
    components(schemas(
        crate::continuity_plans_project_preview::ReadingOrderProjectPreviewRequest,
        crate::continuity_plans_project_preview::ReadingOrderProjectPreviewResponse,
        crate::continuity_plans_project_preview::ReadingOrderProjectPreviewEntry,
        crate::continuity_plans_project_preview::ReadingOrderProjectPreviewConflict,
    ))
)]
struct ContinuityPlansProjectPreviewDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ContinuityPlansProjectPreviewDoc as utoipa::OpenApi>::openapi()
}
