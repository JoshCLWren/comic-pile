//! Route registration for the canonical Reading List release subscriptions.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry delegates `/api/*` requests directly
//! to the inner router built from `mount_all` (#6754); there is no second
//! ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/releases/sources",
            get(release_subscriptions::list_release_sources),
        )
        .route(
            "/api/v2/releases/sources",
            post(release_subscriptions::create_release_source),
        )
        .route(
            "/api/v2/releases/sources/candidates",
            get(release_subscriptions::list_release_candidates),
        )
        .route(
            "/api/v2/releases/sources/{source_id}",
            patch(release_subscriptions::update_release_source),
        )
        .route(
            "/api/v2/releases/sources/{source_id}",
            delete(release_subscriptions::delete_release_source),
        )
        .route(
            "/api/v2/releases/sync/status",
            get(reading_plan_sync::get_sync_status),
        )
        .route(
            "/api/v2/releases/sync/runs",
            post(reading_plan_sync::sync_released_issues_endpoint),
        )
}

/// Documented operations owned by this family. The domain module owns the
/// `utoipa` declarations; the family only decides that they are published.
pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <release_subscriptions::ReleaseSubscriptionsApi as utoipa::OpenApi>::openapi()
}
