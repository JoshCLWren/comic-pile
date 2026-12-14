//! Route registration for the `queue` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/queue-entries/{thread_id}",
            get(queue::get_queue_entry),
        )
        .route(
            "/api/v2/queue-entries/{thread_id}",
            patch(queue::update_queue_entry),
        )
        .route("/api/v2/queue-orders", post(queue::create_queue_order))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/queue-entries/{thread_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/queue-entries/{thread_id}",
            patch(native_dispatch.clone()),
        )
        .route("/api/v2/queue-orders", post(native_dispatch.clone()))
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let doc = crate::queue::QueueApi::openapi();
    doc
}
