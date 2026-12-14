//! Route registration for the `preferences` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6764: handler-coupled registration shared with the canonical contract.
    router.merge(preferences::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/users/me/preferences", get(native_dispatch.clone()))
        .route(
            "/api/v2/users/me/preferences",
            patch(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6935): the handlers own their documentation,
    // so this family registers the same contract it mounts.
    crate::preferences::contract_routes().into_openapi()
}
