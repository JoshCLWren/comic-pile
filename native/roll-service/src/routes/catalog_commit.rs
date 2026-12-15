//! Route registration for the `catalog_commit` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #4549: the former /api/v1/auth/* and /api/auth/* aliases are retired.
        // Canonical /api/v2/auth/* is the only live auth surface; both routers
        // and the CSRF exemption list must stay in sync with this decision.
        .merge(catalog_commit::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract: the handlers own their documentation,
    // so this family registers the same contract it mounts.
    crate::catalog_commit::contract_routes().into_openapi()
}
