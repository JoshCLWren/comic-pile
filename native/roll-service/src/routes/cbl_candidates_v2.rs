//! Route registration for the Reading List CBL candidates collection (#6500).
//!
//! One GET collection serves ranked CBL source candidates with AIP-132
//! pagination for an owned Reading List under the existing
//! `/api/v2/reading-lists/{list_id}` resource.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(cbl_candidates_v2::contract_routes().split_for_parts().0)
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/reading-lists/{list_id}/cblCandidates",
        get(native_dispatch.clone()),
    )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::cbl_candidates_v2::CblCandidatesApi::openapi();
    doc = doc.merge_from(crate::cbl_candidates_v2::contract_routes().into_openapi());
    doc
}
