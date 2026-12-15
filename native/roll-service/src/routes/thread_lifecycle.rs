//! Route registration for the `thread_lifecycle` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5705: AIP-136 advisory collection custom method. It is registered
        // separately from `GET /v2/threads` so the list/filter contract stays
        // untouched. (#6754: this mount is the only registration; the Vercel
        // entry delegates `/api/*` here.)
        .route(
            "/api/v2/threads:checkDuplicates",
            post(thread_lifecycle::check_potential_duplicates_v2),
        )
        // #5932: AIP-136 custom methods on the v2 Thread resource are dispatched
        // on the `:{action}` suffix because matchit rejects a `{param}` followed
        // by literal text. The POST action dispatcher is merged with the
        // PATCH resource method on the same path; method order carries
        // no routing meaning, and the resource methods stay first so the
        // generated route census keeps recording this path's PATCH owner
        // instead of the custom method.
        .route(
            "/api/v2/threads/{thread_id}",
            patch(thread_lifecycle::patch_thread).post(threads_v2::post_thread_v2_action),
        )
        // #5934: the legacy exclude/restore/reactivate writers are retired.
        // Their v2 replacements are `POST /api/v2/queue-exclusions`,
        // `POST /api/v2/queue-exclusions/restore` and
        // `POST /api/v2/threads/{thread_id}:reactivate`; the v1 paths now fall
        // through to the native JSON 404.
        // #5972: the v1 excluded/stale thread read collections are retired; the
        // canonical reads are GET /api/v2/threads?collection=excluded|stale.
        .route(
            "/api/v2/reading-order-groups:resolveMemberships",
            post(thread_lifecycle::resolve_memberships),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::thread_lifecycle::check_potential_duplicates_v2_documentation,),
    components(schemas(
        crate::thread_lifecycle::CheckDuplicatesRequest,
        crate::thread_lifecycle::CheckDuplicatesResponse,
        crate::thread_lifecycle::PotentialDuplicateMatch,
    ))
)]
struct ThreadLifecycleDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <ThreadLifecycleDoc as utoipa::OpenApi>::openapi()
}
