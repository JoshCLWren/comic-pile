//! Route registration for the `reading_mode` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6764: handler-coupled registration shared with the canonical contract.
    router.merge(reading_mode::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6935): the handlers own their documentation,
    // so this family registers the same contract it mounts.
    crate::reading_mode::contract_routes().into_openapi()
}
