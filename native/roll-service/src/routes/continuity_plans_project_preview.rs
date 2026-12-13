//! Route registration for the `continuity_plans_project_preview` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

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
