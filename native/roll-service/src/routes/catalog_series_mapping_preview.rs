//! Route registration for the `catalog_series_mapping_preview` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5716/#5715: AIP-136 stateless collection custom methods are the
        // only live preview surfaces; #5958 retired their v1 aliases.
        .route(
            "/api/v2/seriesMappings:preview",
            post(catalog_series_mapping_preview::preview_series_mappings_v2),
        )
}
