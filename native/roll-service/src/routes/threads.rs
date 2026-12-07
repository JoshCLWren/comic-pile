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
        // #5972: the v1 thread detail and completed-collection reads are
        // retired; the canonical reads are GET /api/v2/threads/{thread_id}
        // and GET /api/v2/threads?collection=completed. The unversioned
        // /api/threads alias remains transitional debt outside this slice.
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
        // #5958: retain the action dispatcher for the still-open #5707/#5709
        // migrations; closed-owner actions no longer dispatch.
        // #5972: the v1 detail read is retired; GET is pinned to the Rust JSON
        // 404 in api/native_api.rs instead of a 405 from this POST-only route.
        .route("/api/v1/threads/{thread_id}", post(native_dispatch.clone()))
        .route("/api/threads/{thread_id}", get(native_dispatch.clone()))
        .route("/api/v2/threads/{thread_id}", get(native_dispatch.clone()))
}
