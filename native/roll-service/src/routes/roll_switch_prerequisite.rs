//! Route registration for the `roll_switch_prerequisite` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the v1 and bare /api recommendation-explanation aliases are
        // retired. The explanation is part of the scoped v2 Roll resources.
        .route(
            "/api/v2/roll/switch-prerequisite",
            post(roll_switch_prerequisite::switch_prerequisite),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #5958: recommendation-explanation v1 and bare aliases are retired;
        // the explanation belongs to the scoped v2 Roll resources.
        .route(
            "/api/v2/roll/switch-prerequisite",
            post(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(crate::roll_switch_prerequisite::switch_prerequisite_documentation,))]
struct RollSwitchPrerequisiteDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <RollSwitchPrerequisiteDoc as utoipa::OpenApi>::openapi()
}
