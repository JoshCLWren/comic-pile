//! Route registration for the `reading_plan_recovery` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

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
