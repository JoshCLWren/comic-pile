//! Route registration for the `roll_offer` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/roll/offer", post(roll_offer::offer))
        .route("/api/v2/roll/unsnooze", post(roll_offer::unsnooze))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/roll/offer", post(native_dispatch.clone()))
        .route("/api/v2/roll/unsnooze", post(native_dispatch.clone()))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::roll_offer::offer_documentation,
        crate::roll_offer::unsnooze_documentation,
    ),
    components(schemas(
        crate::roll_offer::RollOfferRequest,
        crate::roll_offer::RollOfferResponse,
        crate::roll_offer::UnsnoozeRequest,
        crate::roll_offer::UnsnoozeResponse,
    ))
)]
struct RollOfferDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <RollOfferDoc as utoipa::OpenApi>::openapi()
}
