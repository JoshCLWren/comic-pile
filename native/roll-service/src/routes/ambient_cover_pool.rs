//! Route registration for the `ambient_cover_pool` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route(
        "/api/v2/ambientCovers",
        get(issue_cover::ambient_pool::cover_pool),
    )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    crate::issue_cover::ambient_pool::AmbientCoverPoolApi::openapi()
}
