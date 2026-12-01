//! Route registration for the `dependencies` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/dependencies/",
            post(dependencies::create_dependency),
        )
        .route(
            "/api/v2/dependencies/{dependency_id}",
            delete(dependencies::delete_dependency),
        )
        .route(
            "/api/v2/threads/{thread_id}/dependencies",
            get(dependencies::get_thread_dependencies),
        )
        .route(
            "/api/v1/threads/{thread_id}/dependencies",
            get(dependencies::get_thread_dependencies),
        )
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
        .route(
            "/api/v1/threads/{thread_id}/dependencies",
            get(native_dispatch.clone()),
        )
}
