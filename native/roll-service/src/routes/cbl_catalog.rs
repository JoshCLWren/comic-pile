//! Route registration for the `cbl_catalog` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v1/issue-identity/cbl-sources/browse",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v1/issue-identity/cbl-sources/folders",
            get(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}
