//! Route registration for the `dependency_groups` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // The mounted v2 reading-order-group operations come from their handlers
    // (#6762). The retired `groups:batch` and v1 group URLs stay unmounted and
    // terminate at the Rust JSON 404 fallback; v2 is the membership authority.
    router.merge(dependency_groups::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::dependency_groups::contract_routes().into_openapi();
    // `resolveMemberships` is documented by the #6756 thread/queue slice.
    doc = doc.merge_from(crate::dependency_groups::dependency_groups_v2_openapi());
    doc
}
