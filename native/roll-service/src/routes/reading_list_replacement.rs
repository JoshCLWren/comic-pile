//! Route registration for the `reading_list_replacement` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #4026: explicit-target, source-aware replacement with a reversible
    // list-only snapshot. Custom-method spellings follow AIP-136; the
    // existing `reading-lists` collection spelling is retained for callers.
    // #6436: the snapshot lookup lets editors offer Undo after a reload or
    // cache eviction without guessing server state.
    router
        .merge(reading_list_replacement::contract_routes().split_for_parts().0)
        .merge(reading_list_replacement_snapshot::contract_routes().split_for_parts().0)
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::reading_list_replacement::contract_routes().into_openapi();
    doc = doc.merge_from(crate::reading_list_replacement_snapshot::contract_routes().into_openapi());
    doc
}
