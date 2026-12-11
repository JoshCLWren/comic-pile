//! Route registration for the `issue_identity_adoption_preview` family.
//!
//! The v1 adoption-preview route was retired in #6506; it now returns a JSON
//! 404 tombstone from `retired_aliases` (inner router) and the pinned
//! `native_not_found` entry in `api/native_api.rs` (Vercel ingress). The
//! canonical operations are
//!   GET /api/v2/cblSources/{source_id}/adoptionPreview (#6503),
//!   POST /api/v2/cblSources/{source_id}:planAdoption and
//!   POST /api/v2/cblSources/{source_id}:previewReadingGraph (#6504),
//! whose handlers still live in `issue_identity_adoption_preview` /
//! `issue_identity` and are mounted by the `cbl_sources_v2` family.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // v1 adoption-preview retired (#6506); no routes registered here.
    router
}

pub fn ingress<D, T>(router: Router, _native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    // v1 adoption-preview retired (#6506); no routes registered here.
    router
}
