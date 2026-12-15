//! Route registration for the `undo_apply` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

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

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    use utoipa::OpenApi;
    crate::undo_apply::UndoApplyApi::openapi()
}
