//! Route registration for the `reading_orders` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/reading-orders/",
            get(reading_orders::list_reading_orders),
        )
        .route(
            "/api/v2/reading-orders/{reading_order_id}/items",
            post(reading_orders::insert_reading_order_item),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/reading-orders/", get(native_dispatch.clone()))
        .route(
            "/api/v2/reading-orders/{reading_order_id}/items",
            post(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let doc = crate::reading_orders::ReadingOrdersApi::openapi();
    doc
}
