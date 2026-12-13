//! Route registration for the `legacy_dependencies` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/dependencies/blocked",
            get(legacy_dependencies::blocked),
        )
        .route(
            "/api/v2/dependencies/{dependency_id}",
            get(legacy_dependencies::get),
        )
        .route(
            "/api/v2/dependencies/{dependency_id}",
            patch(legacy_dependencies::update),
        )
}
