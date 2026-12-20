//! Route registration for the `issue_identity` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // Issue Identity / CBL Adoption family (#4843): the three CBL source
        // reads mount from their annotated handlers (#6761).
        .merge(issue_identity::contract_routes().split_for_parts().0)
        // #6502: the v1 CBL source comparison POST and the v1 reading-list
        // candidate read were retired here; they remain only as explicit 404
        // tombstones in `retired_aliases`. The canonical operations are
        // POST /api/v2/cblSources:compare (#6499) and
        // GET /api/v2/reading-lists/{list_id}/cblCandidates (#6500).
        //
        // The v2 adoption commit mounts from its annotated handler too.
        .merge(issue_cover::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6761, landed on main as #6983): the v2
    // adoption commit registers from its served handler in `issue_cover`;
    // the three v1 CBL source reads stay same-path-only (see
    // `same_path_openapi`), so they are not part of this v2 document.
    crate::issue_cover::contract_routes().into_openapi()
}

/// Same-path registration for the retained v1 CBL source reads.
/// Published from their annotated handlers (#7425).
pub(crate) fn same_path_openapi() -> utoipa::openapi::OpenApi {
    crate::issue_identity::contract_routes().into_openapi()
}
