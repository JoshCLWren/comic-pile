//! Route registration for the `undo_snapshots` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // Undo snapshots list and restore (issues #4839, #4838/#4335)
        .route(
            "/api/v2/undo/{session_id}/snapshots",
            get(undo_snapshots::list_undo_snapshots),
        )
}
