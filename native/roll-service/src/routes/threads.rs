//! Route registration for the `threads` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #6756: GET /api/v2/threads and GET /api/v2/threads/{thread_id} are
        // mounted from their annotated handlers; the POST Create on the same
        // collection comes from `thread_lifecycle::contract_routes`.
        .merge(threads::contract_routes().split_for_parts().0)
        // #5972: the v1 thread detail and completed-collection reads are
        // retired; the canonical reads are GET /api/v2/threads/{thread_id}
        // and GET /api/v2/threads?collection=completed. The unversioned
        // /api/threads alias remains transitional debt outside this slice.
        // #6684: bounded exact-ID summary batch for the Roll snooze shelf.
        // AIP-136 collection custom method so the `GET /api/v2/threads`
        // list/filter contract stays untouched.
        .merge(thread_summaries::contract_routes().split_for_parts().0)
        .route("/api/threads/{thread_id}", get(threads::get_thread_detail))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/threads",
            get(native_dispatch.clone()).post(native_dispatch.clone()),
        )
        // #5958: retain the action dispatcher for the still-open #5707/#5709
        // migrations; closed-owner actions no longer dispatch.
        // #5972: the v1 detail read is retired; GET is pinned to the Rust JSON
        // 404 in api/native_api.rs instead of a 405 from this POST-only route.
        .route("/api/v1/threads/{thread_id}", post(native_dispatch.clone()))
        // #6684: the snooze-shelf batch read needs its own ingress entry or
        // production requests hit the native JSON 404 before dispatch.
        .route("/api/v2/threads:batchGet", post(native_dispatch.clone()))
        .route("/api/threads/{thread_id}", get(native_dispatch.clone()))
        .route("/api/v2/threads/{thread_id}", get(native_dispatch.clone()))
}
