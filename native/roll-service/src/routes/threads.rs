//! Route registration for the `threads` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;
use utoipa::OpenApi;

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

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Merge order is part of the contract: utoipa keeps the first schema for a
    // name, so the typed v2 `ThreadResponse` must land before the lifecycle
    // module's raw-`Value` emission (#5932). This mirrors the order the former
    // central list used.
    let mut doc = crate::threads_v2::ThreadsV2Api::openapi();
    doc = doc.merge_from(crate::threads_v2::contract_routes().into_openapi());
    doc = doc.merge_from(crate::threads::ThreadsApi::openapi());
    doc = doc.merge_from(crate::threads::contract_routes().into_openapi());
    // #5932: lifecycle merges after the typed v2 schemas above (survivor
    // central-list order); see routes/thread_lifecycle.rs.
    doc = doc.merge_from(crate::thread_lifecycle::contract_routes().into_openapi());
    doc = doc.merge_from(crate::thread_summaries::contract_routes().into_openapi());
    doc
}

/// Same-path registration for the retained v1 / unversioned thread reads.
/// Published from their documented handlers (#7425).
pub(crate) fn same_path_openapi() -> utoipa::openapi::OpenApi {
    crate::threads::ThreadsApi::openapi()
}
