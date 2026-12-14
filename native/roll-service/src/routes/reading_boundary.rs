//! Route registration for the `reading_boundary` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route(
        "/api/v2/reading-boundaries",
        post(reading_boundary::reading_boundary_batch_v2),
    )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/reading-boundaries", post(native_dispatch.clone()))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::reading_boundary::reading_boundary_batch_documentation,),
    components(schemas(
        crate::reading_boundary::ReadingBoundaryBatchRequest,
        crate::reading_boundary::ReadingBoundaryBatchResponseV2,
    ))
)]
struct ReadingBoundaryDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ReadingBoundaryDoc as utoipa::OpenApi>::openapi()
}
