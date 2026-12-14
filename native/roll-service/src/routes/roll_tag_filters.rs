//! Route registration for the reader-owned Roll tag-filter resource.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.
use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route(
        "/api/v2/roll/tagFilters",
        get(roll_tag_filters::get_tag_filters).put(roll_tag_filters::put_tag_filters),
    )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/roll/tagFilters",
        get(native_dispatch.clone()).put(native_dispatch),
    )
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(
    crate::roll_tag_filters::get_tag_filters_documentation,
    crate::roll_tag_filters::put_tag_filters_documentation,
))]
struct RollTagFiltersDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <RollTagFiltersDoc as utoipa::OpenApi>::openapi()
}
