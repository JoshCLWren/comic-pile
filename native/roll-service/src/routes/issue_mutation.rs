//! Route registration for the `issue_mutation` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6742: destructive issue delete is retired (it erased the issue with its
    // position in every plan), so `DELETE /api/v2/issues/{issue_id}` is not
    // registered and the router answers 405 before any writer runs.
    router
        .route(
            "/api/v2/threads/{thread_id}/issues",
            post(issue_mutation::create_issues).get(issue_read::list_thread_issues),
        )
        .route(
            "/api/v2/threads/{thread_id}/issues/preview",
            post(issue_mutation::preview_issue_create),
        )
        .route(
            "/api/v2/threads/{thread_id}/issues/structure-preview",
            post(issue_mutation::preview_issue_structure),
        )
        .route(
            "/api/v2/threads/{thread_id}/issue-order",
            put(issue_mutation::reorder_issues),
        )
}
