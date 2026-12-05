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
        .route(
            "/api/v1/threads/{thread_id}",
            put(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/threads/{thread_id}",
            delete(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
}
