//! Route registration for the `issue_identity` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6766: the v1 CBL source reads (list/{list_id}/by-comicvine-issue)
    // are retired. Canonical discovery lives under v2 CBL routes, so this
    // family no longer mounts the legacy v1 handlers.
    let _ = issue_identity::contract_routes;
    //
    // #6502: the v1 CBL source comparison POST and the v1 reading-list
    // candidate read were retired here; they remain only as explicit 404
    // tombstones in `retired_aliases`. The canonical operations are
    // POST /api/v2/cblSources:compare (#6499) and
    // GET /api/v2/reading-lists/{list_id}/cblCandidates (#6500).
    //
    // The v2 adoption commit mounts from its annotated handler too.
    router.merge(issue_cover::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6761, landed on main as #6983): the v2
    // adoption commit registers from its served handler in `issue_cover`;
    // the v1 CBL source reads are retired (#6766) and not part of this
    // v2 document.
    crate::issue_cover::contract_routes().into_openapi()
}

/// The v1 CBL source reads are retired (#6766); no same-path contract is
/// published. Canonical discovery is documented under the v2 CBL routes.
pub(crate) fn same_path_openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}
