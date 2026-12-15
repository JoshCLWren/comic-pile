//! Route registration for the `undo_apply` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore",
            post(undo_apply::undo_to_snapshot),
        )
        .route(
            "/api/v2/undo/snapshots/{snapshot_id}/restore",
            post(undo_apply::sessionless::undo_snapshot),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/undo/snapshots/{snapshot_id}/restore",
            post(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::undo_apply::UndoApplyApi::openapi()
}
