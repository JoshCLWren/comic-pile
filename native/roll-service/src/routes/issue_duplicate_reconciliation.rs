//! Route registration for the `issue_duplicate_reconciliation` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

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

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route(
            "/api/v2/issue-duplicate-reconciliation/detect",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/issue-duplicate-reconciliation/preview",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/issue-duplicate-reconciliation/apply",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/issue-duplicate-reconciliation/undo",
            post(native_dispatch.clone()),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Same-path-only family: these operations retain their pre-cutover wire
    // contract and are published by `same_path_openapi()` (which merges
    // `IssueDuplicateReconciliationApi`), not by the canonical v2 document.
    // Contributing them here would mark them `x-comicpile-native-v2` in the
    // client snapshot and change the retained same-path publication.
    utoipa::openapi::OpenApi::default()
}
