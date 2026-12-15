//! Route registration for the `releases` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the release-writer v1 endpoints are retired; the canonical
        // v2 releases list is the only live release read. Release writing is
        // performed by the dedicated release-writer workflow, not an alias.
        .merge(releases::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // The live public releases read is documented from its handler (#6963, via
    // `contract_routes`); the retired v1 release writers stay unpublished.
    crate::releases::contract_routes().into_openapi()
}
