//! Route registration for the `queue_exclusions` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/queue-exclusions",
            post(queue_exclusions::bulk_exclude),
        )
        .route(
            "/api/v2/queue-exclusions/status:check",
            post(queue_exclusions::check_excluded_status),
        )
        .route(
            "/api/v2/queue-exclusions/restore",
            post(queue_exclusions::bulk_restore),
        )
        .route(
            "/api/v2/queue-exclusions:stopReadingSeries",
            post(stop_reading_series::stop_reading_series),
        )
        .route(
            "/api/v2/queue-exclusions:resumeReadingSeries",
            post(stop_reading_series::resume_reading_series),
        )
        .route(
            "/api/v2/queue-exclusion-groups/{group_id}/restore",
            post(queue_exclusions::restore_group),
        )
}
