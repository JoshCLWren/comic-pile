//! Route registration for the `undo_apply` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #3230: the session-keyed restore route is deleted (tombstoned at the
    // ingress); only the event-keyed correction remains mounted.
    router.route(
        "/api/v2/undo/snapshots/{snapshot_id}/restore",
        post(undo_apply::sessionless::undo_snapshot),
    )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::undo_apply::UndoApplyApi::openapi()
}

/// Same-path registration for the retained undo surface.
/// Published from its documented handlers (#7425).
pub(crate) fn same_path_openapi() -> utoipa::openapi::OpenApi {
    crate::undo_apply::UndoApplyApi::openapi()
}
