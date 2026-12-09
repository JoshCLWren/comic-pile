//! Route registration for the `retired_aliases` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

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
        // dispatcher still owns this path for the open #5707 migrations, so GET
        // needs an explicit 404 pin instead of axum's 405 method fallback.
        .route(
            "/api/v1/threads/{thread_id}",
            get(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        // #5713/#6502: the v1 CBL compare is retired. An explicit tombstone
        // is required because the still-owned GET
        // /api/v1/issue-identity/cbl-sources/{list_id} route would otherwise
        // answer 405 (list_id="compare") instead of the required 404. The
        // v1 candidates path has no overlapping pattern and falls through
        // to the router 404 fallback.
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
}
