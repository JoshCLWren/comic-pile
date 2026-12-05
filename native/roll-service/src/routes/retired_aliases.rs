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
        // #5713: comparison and Reading List candidate discovery are v2-only.
        // The POST tombstone is required because the still-owned
        // GET /api/v1/issue-identity/cbl-sources/{list_id} would otherwise
        // answer 405 for the retired method. The GET tombstone keeps the
        // candidate path an explicit 404 on both routers.
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            get(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
}
