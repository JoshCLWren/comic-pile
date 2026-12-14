//! Route registration for the `roll_reset` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route("/api/v2/roll/reset", post(roll_reset::reset))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/roll/reset", post(native_dispatch.clone()))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::roll_reset::reset_documentation,),
    components(schemas(
        crate::roll_reset::ResetDiceRequest,
        crate::roll_reset::ResetDiceResponse,
    ))
)]
struct RollResetDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <RollResetDoc as utoipa::OpenApi>::openapi()
}
