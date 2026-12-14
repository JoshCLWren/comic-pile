//! Route registration for the `reading_plan_sync` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the scheduled release-sync cron now targets a canonical v2
        // path. The handler, CRON_SECRET gate and wire response are unchanged.
        .route(
            "/api/v2/cron/release-sync",
            get(reading_plan_sync::scheduled_release_sync_cron),
        )
        .route(
            "/api/v2/reading-plan-sync/status",
            get(reading_plan_sync::get_sync_status),
        )
        .route(
            "/api/v2/reading-plan-sync/runs",
            post(reading_plan_sync::sync_released_issues_endpoint),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #5958: the real Vercel Cron now targets the canonical v2 path.
        .route("/api/v2/cron/release-sync", get(native_dispatch.clone()))
        .route(
            "/api/v2/reading-plan-sync/status",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-plan-sync/runs",
            post(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let doc = crate::reading_plan_sync::ReadingPlanSyncApi::openapi();
    doc
}
