//! Route registration for the `issue_duplicate_reconciliation` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/issue-duplicate-reconciliation/detect",
            get(issue_duplicate_reconciliation::detect_duplicates),
        )
        .route(
            "/api/v2/issue-duplicate-reconciliation/preview",
            post(issue_duplicate_reconciliation::preview_reconciliation),
        )
        .route(
            "/api/v2/issue-duplicate-reconciliation/apply",
            post(issue_duplicate_reconciliation::apply_reconciliation),
        )
        .route(
            "/api/v2/issue-duplicate-reconciliation/undo",
            post(issue_duplicate_reconciliation::undo_reconciliation),
        )
}
