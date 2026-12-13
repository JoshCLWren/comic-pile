//! Route registration for the `releases` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the release-writer v1 endpoints are retired; the canonical
        // v2 releases list is the only live release read. Release writing is
        // performed by the dedicated release-writer workflow, not an alias.
        .route("/api/v2/releases", get(releases::list))
}
