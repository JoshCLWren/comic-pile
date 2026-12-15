//! Route registration for the `metrics` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(metrics::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // #6765: the handler owns its documentation, so this family registers
    // the same contract it mounts.
    crate::metrics::contract_routes().into_openapi()
}
