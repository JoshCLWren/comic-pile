//! Route registration for the Reading List CBL candidates collection (#6500).
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(cbl_candidates_v2::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    let mut doc = crate::cbl_candidates_v2::CblCandidatesApi::openapi();
    doc = doc.merge_from(crate::cbl_candidates_v2::contract_routes().into_openapi());
    doc
}
