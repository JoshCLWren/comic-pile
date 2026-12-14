//! Route registration for the `reading_mode` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6764: handler-coupled registration shared with the canonical contract.
    router.merge(reading_mode::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/reading-mode", get(native_dispatch.clone()))
        .route("/api/v2/reading-mode", put(native_dispatch.clone()))
        .route(
            "/api/v2/reading-mode/suggestion-dismissals",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-mode/suggestions",
            post(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6935): the handlers own their documentation,
    // so this family registers the same contract it mounts.
    crate::reading_mode::contract_routes().into_openapi()
}
