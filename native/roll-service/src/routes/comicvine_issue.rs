//! Route registration for the `comicvine_issue` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(comicvine_issue::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // #6982: the issue intelligence read registers from its handler;
    // `ComicVineIssueApi` keeps only its schemas and bearer scheme.
    crate::comicvine_issue::ComicVineIssueApi::openapi()
        .merge_from(crate::comicvine_issue::contract_routes().into_openapi())
}
