//! Route registration for the `issue_identity_adoption_preview` family.
//!
//! The v1 adoption-preview route was retired in #6506; it now returns a
//! JSON 404 tombstone from the main issue_identity ingress allowlist.
//! The canonical v2 endpoints are:
//!   GET /api/v2/cblSources/{source_id}/adoptionPreview
//!   POST /api/v2/cblSources/{source_id}:planAdoption
//!   POST /api/v2/cblSources/{source_id}:previewReadingGraph

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // v1 adoption-preview retired; no routes registered here.
    router
}

pub fn ingress<D, T>(router: Router, _native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    // v1 adoption-preview retired; no routes registered here.
    router
}
