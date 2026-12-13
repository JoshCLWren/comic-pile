//! Route registration for the `bootstrap` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/roll/bootstrap", get(bootstrap::bootstrap_v2))
        .route(
            "/api/v2/readingSessions",
            post(bootstrap::initialize_session),
        )
}
