//! Route registration for the `issue_identity_cbl_reading_graph_preview` family.
//!
//! The v1 reading-graph-preview route was retired in #6506; it now returns a
//! JSON 404 tombstone from `retired_aliases` (inner router) and the pinned
//! `native_not_found` entry in `api/native_api.rs` (Vercel ingress). The
//! canonical operation is
//!   POST /api/v2/cblSources/{source_id}:previewReadingGraph (#6504),
//! whose dispatcher in `cbl_sources_v2::plan_preview` still calls
//! `issue_identity_cbl_reading_graph_preview::preview_cbl_reading_graph_handler`.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // v1 reading-graph-preview retired (#6506); no routes registered here.
    router
}

pub fn ingress<D, T>(router: Router, _native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    // v1 reading-graph-preview retired (#6506); no routes registered here.
    router
}
