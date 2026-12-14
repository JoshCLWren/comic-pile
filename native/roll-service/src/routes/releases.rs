//! Route registration for the `releases` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the release-writer v1 endpoints are retired; the canonical
        // v2 releases list is the only live release read. Release writing is
        // performed by the dedicated release-writer workflow, not an alias.
        .route("/api/v2/releases", get(releases::list))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/releases", get(native_dispatch.clone()))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::releases::list_documentation,
        crate::releases::get_documentation,
        crate::releases::reconcile_documentation,
        crate::releases::publish_documentation,
        crate::releases::retract_documentation,
    ),
    components(schemas(
        crate::releases::PublicReleaseResponse,
        crate::releases::ReleaseListResponse,
    ))
)]
struct ReleasesDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ReleasesDoc as utoipa::OpenApi>::openapi()
}
