//! Route registration for the `dice_api` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route("/api/v2/roll/dice-command", post(dice_api::manual_die))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/roll/dice-command", post(native_dispatch.clone()))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::dice_api::manual_die_documentation,),
    components(schemas(crate::dice_api::ManualDieRequest, crate::dice_api::DiceCommandReceipt,))
)]
struct DiceApiDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <DiceApiDoc as utoipa::OpenApi>::openapi()
}
