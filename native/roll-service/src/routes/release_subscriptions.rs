//! Route registration for the canonical Reading List release subscriptions.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/releases/sources",
            get(native_dispatch.clone()).post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/releases/sources/candidates",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/releases/sources/{source_id}",
            patch(native_dispatch.clone()).delete(native_dispatch.clone()),
        )
        .route("/api/v2/releases/sync/status", get(native_dispatch.clone()))
        .route("/api/v2/releases/sync/runs", post(native_dispatch))
}

/// Documented operations owned by this family. The domain module owns the
/// `utoipa` declarations; the family only decides that they are published.
pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <release_subscriptions::ReleaseSubscriptionsApi as utoipa::OpenApi>::openapi()
}
