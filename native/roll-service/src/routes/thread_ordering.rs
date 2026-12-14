//! Route registration for the `thread_ordering` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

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
        .route(
            "/api/v2/threads/{thread_id}/readingOrders",
            get(thread_ordering::get_thread_reading_orders_v2),
        )
        // #5977: canonical AIP-122 spelling of the related-thread read.
        .route(
            "/api/v2/threads/{thread_id}/connections",
            get(threads_v2::get_thread_connections_v2),
        )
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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v1/threads/{thread_id}/dependency-order-check",
            get(native_dispatch.clone()),
        )
        // #5958: closed-owner v1 issue/read/reorder/reading-order slices and
        // the test-only backdate writer are retired. The v2 resources below
        // are the only live surface for those behaviors.
        // #5715: canonical v2 spelling of the same owner-scoped read.
        .route(
            "/api/v2/threads/{thread_id}/readingOrders",
            get(native_dispatch.clone()),
        )
        // #5977: canonical AIP-122 spelling of the related-thread read.
        .route(
            "/api/v2/threads/{thread_id}/connections",
            get(native_dispatch.clone()),
        )
        // #5976: canonical v2 thread reading-eligibility reads.
        .route(
            "/api/v2/threads/{thread_id}/eligibility",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/threads:explainEligibility",
            post(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::thread_ordering::thread_reading_orders_v2_documentation,),
    components(schemas(
        crate::thread_ordering::ThreadReadingOrdersResponse,
        crate::thread_ordering::ReadingOrderResponse,
        crate::thread_ordering::ReadingOrderItemResponse,
    ))
)]
struct ThreadOrderingDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = <ThreadOrderingDoc as utoipa::OpenApi>::openapi();
    doc = doc.merge_from(crate::thread_eligibility::ThreadEligibilityV2Api::openapi());
    doc
}
