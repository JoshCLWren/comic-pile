//! Route registration for the `threads` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/threads",
            get(threads::list_threads).post(thread_lifecycle::create_thread_v2),
        )
        // #5972: the v1 thread detail read is retired; the canonical read is
        // GET /api/v2/threads/{thread_id}. The unversioned alias remains a
        // transitional surface outside this slice.
        .route("/api/threads/{thread_id}", get(threads::get_thread_detail))
        .route(
            "/api/v2/threads/{thread_id}",
            get(threads::get_thread_detail),
        )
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
        // #5972: the v1 thread detail read is retired (GET 404). Keep the POST
        // action dispatcher for the still-open #5707/#5709 migrations; closed-owner
        // actions no longer dispatch. PUT/DELETE remain retired tombstones.
        .route(
            "/api/v1/threads/{thread_id}",
            get(|| async { ApiError::NotFound("Not Found".to_string()) })
                .put(|| async { ApiError::NotFound("Not Found".to_string()) })
                .delete(|| async { ApiError::NotFound("Not Found".to_string()) })
                .post(native_dispatch.clone()),
        )
        .route("/api/threads/{thread_id}", get(native_dispatch.clone()))
        .route("/api/v2/threads/{thread_id}", get(native_dispatch.clone()))
}
