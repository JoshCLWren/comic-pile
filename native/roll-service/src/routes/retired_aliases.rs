//! Route registration for the `retired_aliases` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: retired method pins. These paths overlap the still-owned
        // GET /api/v1/threads/{thread_id} catch-all; without explicit pins
        // axum's method fallback would answer 405 instead of the 404 the
        // retirement contract requires. They dispatch no application logic.
        .route(
            "/api/v1/threads/check-duplicates",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/threads/groups:batch",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        // #5934: the reactivate writer is retired. An explicit tombstone is
        // required because the still-owned POST /api/v1/threads/{thread_id}
        // action dispatcher would otherwise answer 401 for anonymous callers
        // and 404 only after authentication.
        .route(
            "/api/v1/threads/reactivate",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/threads/{thread_id}",
            put(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/threads/{thread_id}",
            delete(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        // #5972: the v1 thread detail read is retired. The POST action
        // dispatcher was retired in #8142; keep explicit 404 pins so method
        // fallback never answers 405 for this retired path.
        .route(
            "/api/v1/threads/{thread_id}",
            get(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/threads/{thread_id}",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        // #6502: the v1 CBL source comparison POST and the v1 reading-list
        // candidate read are retired; the canonical operations are
        // POST /api/v2/cblSources:compare (#6499) and
        // GET /api/v2/reading-lists/{list_id}/cblCandidates (#6500).
        // The comparison POST overlaps the still-owned
        // GET /api/v1/issue-identity/cbl-sources/{list_id} route, so an explicit
        // tombstone is required to answer 404 instead of 405. The candidates
        // read keeps its own tombstone so both retired v1 operations fail
        // with the same JSON 404 on every deployment surface (#6754: this
        // router is the only registry the Vercel entry delegates to).
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            get(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
}

/// The legacy `/api/v1/continuity-rules...` surface is retired and returns the
/// Rust JSON 404. Its contract is no longer published (#6986), so this family
/// contributes no operations to the canonical contract.
pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}
