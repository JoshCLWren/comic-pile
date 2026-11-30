//! Route registration for the `session_list` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/readingSessions", get(native_dispatch.clone()))
        .route("/api/v2/readingSessions", post(native_dispatch.clone()))
        .route(
            "/api/v2/readingSessions/{session_id}",
            get(native_dispatch.clone()),
        )
}
