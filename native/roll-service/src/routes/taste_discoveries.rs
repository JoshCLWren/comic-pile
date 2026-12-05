//! Route registration for the `taste_discoveries` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v1/taste/discoveries",
            get(taste_discoveries::list_taste_discoveries),
        )
        .route(
            "/api/v1/taste/discoveries/{signal_id}/dismiss",
            post(taste_discoveries::dismiss_taste_discovery),
        )
        .route(
            "/api/v2/users/me/tasteDiscoveries",
            get(taste_discoveries::list_taste_discoveries_v2),
        )
        .route(
            "/api/v2/users/me/tasteDiscoveries/{id}:dismiss",
            post(taste_discoveries::dismiss_taste_discovery_v2),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v1/taste/discoveries", get(native_dispatch.clone()))
        .route(
            "/api/v1/taste/discoveries/{signal_id}/dismiss",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/users/me/tasteDiscoveries",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/users/me/tasteDiscoveries/{id}:dismiss",
            post(native_dispatch.clone()),
        )
}
