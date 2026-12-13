//! Route registration for the `issue_read` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route("/api/v2/issues/{issue_id}", get(issue_read::get_issue))
        .route(
            "/api/v2/issues/{issue_id}/dependencies",
            get(issue_read::get_issue_dependencies),
        )
        .route(
            "/api/v2/threads/{thread_id}/issueDependencies",
            get(issue_read::get_thread_issue_dependencies),
        )
}
