//! Route registration for the `catalog_commit` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #4549: the former /api/v1/auth/* and /api/auth/* aliases are retired.
        // Canonical /api/v2/auth/* is the only live auth surface; both routers
        // and the CSRF exemption list must stay in sync with this decision.
        .route(
            "/api/v2/series-mapping-commits",
            post(catalog_commit::commit_series_mapping_handler),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/series-mapping-commits",
        post(native_dispatch.clone()),
    )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::catalog_commit::commit_documentation,),
    components(schemas(
        crate::catalog_commit::CommitRequest,
        crate::catalog_commit::CommitResponse,
        crate::catalog_commit::CommitSeriesMapping,
    ))
)]
struct CatalogCommitDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <CatalogCommitDoc as utoipa::OpenApi>::openapi()
}
