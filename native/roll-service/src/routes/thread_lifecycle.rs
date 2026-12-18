//! Route registration for the `thread_lifecycle` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #6756: the v2 Create, the PATCH resource method, the #5705
        // AIP-136 advisory `:checkDuplicates` collection method and the
        // `:resolveMemberships` batch action are mounted from their
        // annotated handlers.
        .merge(thread_lifecycle::contract_routes().split_for_parts().0)
        // #5932: AIP-136 custom methods on the v2 Thread resource are dispatched
        // on the `:{action}` suffix because matchit rejects a `{param}` followed
        // by literal text. axum merges this POST into the PATCH method router
        // registered on the same path above.
        .route(
            "/api/v2/threads/{thread_id}",
            post(threads_v2::post_thread_v2_action),
        )
    // #5934: the legacy exclude/restore/reactivate writers are retired.
    // Their v2 replacements are `POST /api/v2/queue-exclusions`,
    // `POST /api/v2/queue-exclusions/restore` and
    // `POST /api/v2/threads/{thread_id}:reactivate`; the v1 paths now fall
    // through to the native JSON 404.
    // #5972: the v1 excluded/stale thread read collections are retired; the
    // canonical reads are GET /api/v2/threads?collection=excluded|stale.
    // #6756: POST /api/v2/reading-order-groups:resolveMemberships is
    // mounted from its annotated handler through `contract_routes`.
}

// No `openapi` registration here: merge order is part of the contract
// (#5932) -- the typed v2 `ThreadResponse` from `threads_v2` must land
// before this module's raw-`Value` emission of the same schema name, so
// `routes::threads::openapi` merges `thread_lifecycle::contract_routes`
// at that position instead of this family registering independently.
