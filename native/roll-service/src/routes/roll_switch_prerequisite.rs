//! Route registration for the `roll_switch_prerequisite` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // Each operation is registered from its documented handler (#6758).
    router.merge(
        roll_switch_prerequisite::contract_routes()
            .split_for_parts()
            .0,
    )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::roll_switch_prerequisite::contract_routes().into_openapi()
}
