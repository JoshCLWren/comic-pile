//! Route registration for the `undo_snapshots` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // Undo snapshots list and restore (issues #4839, #4838/#4335)
        .route(
            "/api/v2/undo/{session_id}/snapshots",
            get(undo_snapshots::list_undo_snapshots),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route(
        "/api/v2/undo/{session_id}/snapshots",
        get(native_dispatch.clone()),
    )
}
