//! Route registration for the `thread_ordering` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the `{thread_id}:action` dispatcher stays mounted only for
        // the still-open #5707 (migrate/current-issue) migration. #5979
        // retired the blocking-info action after its v2 eligibility
        // replacements landed; no new caller may use these v1 custom methods.
        .route(
            "/api/v1/threads/{thread_id}",
            post(thread_ordering::post_thread_action),
        )
        .route(
            "/api/v1/threads/{thread_id}/dependency-order-check",
            get(thread_ordering::check_thread_dependency_order),
        )
        // #5958: all v1 issue-list, creator, reorder, validation and
        // reading-order Thread slices are retired; their v2 resources are the
        // only live surface.
        // #6756: both are registered from their documented handlers.
        .merge(thread_ordering::contract_routes().split_for_parts().0)
        // #5977: canonical AIP-122 spelling of the related-thread read.
        .merge(threads_v2::contract_routes().split_for_parts().0)
        // #5976/#6762: canonical v2 thread reading-eligibility reads,
        // registered from their handlers.
        .merge(thread_eligibility::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::thread_ordering::contract_routes().into_openapi();
    doc = doc.merge_from(crate::thread_eligibility::contract_routes().into_openapi());
    doc
}

/// Same-path registration for the retained v1 thread-action surface
/// (migrate/current-issue and the dependency-order check).
/// Published from its documented handlers (#7425).
pub(crate) fn same_path_openapi() -> utoipa::openapi::OpenApi {
    crate::thread_ordering::ThreadOrderingApi::openapi()
}
