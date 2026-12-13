//! Route registration for the `session_list` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // Canonical AIP-122 reading-session collection (#5708). All verbs live
        // under the one lowerCamelCase resource name; no hyphenated v2 alias
        // and no Rust-served v1 session route is published.
        .route(
            "/api/v2/readingSessions",
            get(session_list::list_reading_sessions),
        )
        .route(
            "/api/v2/readingSessions/{session_id}",
            get(session_list::get_reading_session),
        )
}
