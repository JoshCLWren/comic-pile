//! Route registration for the `dependencies` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // Also serves the legacy blocked list and note read/update (#6762).
    router.merge(dependencies::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/dependencies/", post(native_dispatch.clone()))
        .route(
            "/api/v2/dependencies/{dependency_id}",
            get(native_dispatch.clone())
                .patch(native_dispatch.clone())
                .delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/threads/{thread_id}/dependencies",
            get(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let doc = crate::dependencies::contract_routes().into_openapi();
    doc
}
