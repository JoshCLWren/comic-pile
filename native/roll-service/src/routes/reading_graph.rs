//! Route registration for the `reading_graph` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/reading-graph", get(reading_graph::reading_graph))
        .route("/api/v2/reading-graph/repairs", post(reading_graph::repair))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/reading-graph", get(native_dispatch.clone()))
        .route(
            "/api/v2/reading-graph/repairs",
            post(native_dispatch.clone()),
        )
}
