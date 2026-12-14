//! Route registration for the `tags` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(tags::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/tags", get(native_dispatch.clone()))
        .route("/api/v2/tags", post(native_dispatch.clone()))
        .route(
            "/api/v2/tags/effective/issues/{issue_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/effective/threads/{thread_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/effective/threads/{thread_id}/issues",
            get(native_dispatch.clone()),
        )
        .route("/api/v2/tags/{tag_id}", get(native_dispatch.clone()))
        .route("/api/v2/tags/{tag_id}", patch(native_dispatch.clone()))
        .route("/api/v2/tags/{tag_id}", delete(native_dispatch.clone()))
        .route("/api/v2/tags/{tag_id}/usage", get(native_dispatch.clone()))
        .route(
            "/api/v2/tags/{tag_id}/assignments",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/{tag_id}/assignments/{target_type}/{target_id}",
            delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/{tag_id}/assignment-batches",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/tags/{tag_id}/unassignment-batches",
            post(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6764): the handlers own their documentation,
    // so this family registers the same contract it mounts.
    crate::tags::contract_routes().into_openapi()
}
