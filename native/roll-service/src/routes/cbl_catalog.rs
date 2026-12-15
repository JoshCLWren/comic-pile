//! Route registration for the `cbl_catalog` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the v1 issue-comicvine and import-status aliases are retired;
        // the v2 scoped reads above are the only live ComicVine surface.
        .route(
            "/api/v1/issue-identity/cbl-sources/browse",
            get(cbl_catalog::browse_cbl_source_catalog),
        )
        .route(
            "/api/v1/issue-identity/cbl-sources/folders",
            get(cbl_catalog::list_cbl_source_folders),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}
