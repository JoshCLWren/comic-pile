//! Route registration for the `reading_plan_sync` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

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
