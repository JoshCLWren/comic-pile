//! Route registration for the `reading_orders` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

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

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    crate::reading_orders::ReadingOrdersApi::openapi()
}
