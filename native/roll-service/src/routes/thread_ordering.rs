//! Route registration for the `thread_ordering` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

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
        // #5976: canonical v2 thread reading-eligibility reads.
        .route(
            "/api/v2/threads/{thread_id}/eligibility",
            get(thread_eligibility::get_thread_eligibility_v2),
        )
        .route(
            "/api/v2/threads:explainEligibility",
            post(thread_eligibility::explain_eligibility_v2),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    let mut doc = crate::thread_ordering::contract_routes().into_openapi();
    doc = doc.merge_from(crate::thread_eligibility::ThreadEligibilityV2Api::openapi());
    doc
}
