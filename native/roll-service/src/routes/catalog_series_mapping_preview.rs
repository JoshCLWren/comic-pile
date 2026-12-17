//! Route registration for the `catalog_series_mapping_preview` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(
        catalog_series_mapping_preview::contract_routes()
            .split_for_parts()
            .0,
    )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6760): the handler owns its documentation, so
    // this family registers the same contract it mounts; the `HTTPBearer`
    // scheme is declared by the canonical runtime contract this merges into.
    catalog_series_mapping_preview::contract_routes().into_openapi()
}
