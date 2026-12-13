//! Route registration for the `roll_switch_prerequisite` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the v1 and bare /api recommendation-explanation aliases are
        // retired. The explanation is part of the scoped v2 Roll resources.
        .route(
            "/api/v2/roll/switch-prerequisite",
            post(roll_switch_prerequisite::switch_prerequisite),
        )
}
