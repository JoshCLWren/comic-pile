//! Route registration for the `comicvine_v2` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // Canonical native v2 ComicVine routes (#4835), mounted from their
    // annotated handlers (#6761).
    router.merge(comicvine_v2::contract_routes().split_for_parts().0)
}
