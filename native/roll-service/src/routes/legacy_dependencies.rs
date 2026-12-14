//! Route registration for the `legacy_dependencies` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/dependencies/blocked",
            get(legacy_dependencies::blocked),
        )
        .route(
            "/api/v2/dependencies/{dependency_id}",
            get(legacy_dependencies::get),
        )
        .route(
            "/api/v2/dependencies/{dependency_id}",
            patch(legacy_dependencies::update),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/dependencies/blocked", get(native_dispatch.clone()))
}
