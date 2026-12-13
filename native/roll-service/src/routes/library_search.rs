//! Route registration for the `library_search` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5959: read-only discovery. Neither operation writes eligibility,
        // so browsing facets and filters can never change Roll output.
        .route("/api/v2/library/facets", get(library_search::facets))
        .route("/api/v2/library/issueMatches", get(library_search::search))
}
