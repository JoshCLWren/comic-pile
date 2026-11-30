//! Route registration for the `thread_lifecycle` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5705: AIP-136 advisory collection custom method. It is registered
        // separately from `GET /v2/threads` so the list/filter contract stays
        // untouched, and the Vercel entry has a matching outer route.
        .route(
            "/api/v2/threads:checkDuplicates",
            post(thread_lifecycle::check_potential_duplicates_v2),
        )
        // #5932: AIP-136 custom methods on the v2 Thread resource are dispatched
        // on the `:{action}` suffix because matchit rejects a `{param}` followed
        // by literal text. The POST action dispatcher is merged with the
        // PATCH/DELETE resource methods on the same path; method order carries
        // no routing meaning, and the resource methods stay first so the
        // generated route census keeps recording this path's PATCH owner
        // instead of the custom method.
        .route(
            "/api/v2/threads/{thread_id}",
            patch(thread_lifecycle::patch_thread)
                .delete(thread_lifecycle::delete_thread_v2)
                .post(threads_v2::post_thread_v2_action),
        )
        .route(
            "/api/v1/threads/excluded/threads",
            get(thread_lifecycle::list_excluded_threads),
        )
        .route(
            "/api/v1/threads/reactivate",
            post(thread_lifecycle::reactivate_thread),
        )
        .route(
            "/api/v1/threads/stale",
            get(thread_lifecycle::list_stale_threads),
        )
        .route(
            "/api/v1/threads/{thread_id}/exclude",
            post(thread_lifecycle::exclude_thread),
        )
        .route(
            "/api/v1/threads/{thread_id}/restore",
            post(thread_lifecycle::restore_thread),
        )
        .route(
            "/api/v1/threads/{thread_id}/set-pending",
            post(thread_lifecycle::set_pending_thread),
        )
        // #5958: the v1 group-order writer is retired; v2 membership/range
        // resources are the only live group-authority surface.
        .route(
            "/api/v2/reading-order-groups:resolveMemberships",
            post(thread_lifecycle::resolve_memberships),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #5705: the advisory duplicate check is an AIP-136 collection custom
        // method. The inner service registers it too, but this Vercel entry owns
        // a separate route table: without a matching route here a deployed
        // request hits native_not_found before the handler runs.
        .route(
            "/api/v2/threads:checkDuplicates",
            post(native_dispatch.clone()),
        )
        // #5950: `PATCH`/`DELETE /api/v2/threads/{thread_id}` are the only
        // authority for the Edit Series rename and delete actions. The inner
        // service registers them, but this Vercel entry owns a separate route
        // table: without a matching entry here the fallback returns the Rust
        // JSON 404 (`{"detail":"Not Found"}`) before either handler runs, so a
        // confirmed series delete and a title rename both failed in production.
        // #5932: the `POST /api/v2/threads/{thread_id}:reactivate` custom method
        // shares this inner path (the service dispatches on the colon suffix),
        // so POST must be merged into this entry too, or the fallback 404s
        // before the dispatched handler can authenticate. Keep this table in
        // sync with the inner comicpile_roll_service router.
        .route(
            "/api/v2/threads/{thread_id}",
            patch(native_dispatch.clone())
                .delete(native_dispatch.clone())
                .post(native_dispatch.clone()),
        )
        .route(
            "/api/v1/threads/excluded/threads",
            get(native_dispatch.clone()),
        )
        .route("/api/v1/threads/reactivate", post(native_dispatch.clone()))
        .route("/api/v1/threads/stale", get(native_dispatch.clone()))
        .route(
            "/api/v1/threads/{thread_id}/exclude",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v1/threads/{thread_id}/restore",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v1/threads/{thread_id}/set-pending",
            post(native_dispatch.clone()),
        )
        // #5958: the v1 group-order writer is retired; v2 membership/range
        // resources are the only live group-authority surface.
        // #5711: the v2 crossover-membership surface is the single authority.
        // The Vercel entry needs its own route registrations; without them the
        // native_not_found fallback returns a JSON 404 before dispatch.
        .route(
            "/api/v2/reading-order-groups:resolveMemberships",
            post(native_dispatch.clone()),
        )
}
