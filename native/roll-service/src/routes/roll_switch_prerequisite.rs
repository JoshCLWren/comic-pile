//! Route registration for the `roll_switch_prerequisite` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // Each operation is registered from its documented handler (#6758).
    router.merge(
        roll_switch_prerequisite::contract_routes()
            .split_for_parts()
            .0,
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

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::roll_switch_prerequisite::contract_routes().into_openapi()
}
