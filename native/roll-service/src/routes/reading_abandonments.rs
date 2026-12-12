//! Route registration for the `reading_abandonments` family (#6746).
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/reading-abandonments/preview",
            post(reading_abandonments::preview),
        )
        .route(
            "/api/v2/reading-abandonments",
            post(reading_abandonments::commit),
        )
        .route(
            "/api/v2/reading-abandonments/{operation_id}/restore",
            post(reading_abandonments::restore),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/reading-abandonments/preview",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-abandonments",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-abandonments/{operation_id}/restore",
            post(native_dispatch.clone()),
        )
}
