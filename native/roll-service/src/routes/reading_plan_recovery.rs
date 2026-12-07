//! Route registration for the `reading_plan_recovery` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/continuity-plans/{plan_id}/recovery",
            get(reading_plan_recovery::preview),
        )
        .route(
            "/api/v2/continuity-plans/{plan_id}/recovery",
            post(reading_plan_recovery_relink::relink),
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
