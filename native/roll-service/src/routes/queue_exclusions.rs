//! Route registration for the `queue_exclusions` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .merge(queue_exclusions::contract_routes().split_for_parts().0)
        .route(
            "/api/v2/queue-exclusions:stopReadingSeries",
            post(stop_reading_series::stop_reading_series),
        )
        .route(
            "/api/v2/queue-exclusions:resumeReadingSeries",
            post(stop_reading_series::resume_reading_series),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/queue-exclusions", post(native_dispatch.clone()))
        .route(
            "/api/v2/queue-exclusions/status:check",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/queue-exclusions/restore",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/queue-exclusions:stopReadingSeries",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/queue-exclusions:resumeReadingSeries",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/queue-exclusion-groups/{group_id}/restore",
            post(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::queue_exclusions::contract_routes().into_openapi();
    doc = doc.merge_from(crate::stop_reading_series::StopReadingSeriesApi::openapi());
    doc
}
