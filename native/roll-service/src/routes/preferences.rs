//! Route registration for the `preferences` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/users/me/preferences",
            get(preferences::get_user_preferences),
        )
        .route(
            "/api/v2/users/me/preferences",
            patch(preferences::patch_user_preferences),
        )
}
