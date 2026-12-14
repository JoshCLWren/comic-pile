//! Route registration for the `retired_aliases` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: retired method pins. These paths overlap the still-owned
        // GET /api/v1/threads/{thread_id} catch-all; without explicit pins
        // axum's method fallback would answer 405 instead of the 404 the
        // retirement contract requires. They dispatch no application logic.
        .route(
            "/api/v1/threads/check-duplicates",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/threads/groups:batch",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        // #5934: the reactivate writer is retired. An explicit tombstone is
        // required because the still-owned POST /api/v1/threads/{thread_id}
        // action dispatcher would otherwise answer 401 for anonymous callers
        // and 404 only after authentication.
        .route(
            "/api/v1/threads/reactivate",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/threads/{thread_id}",
            put(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/threads/{thread_id}",
            delete(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        // #5972: the v1 thread detail read is retired. The POST action
        // dispatcher still owns this path for the open #5707 migrations, so GET
        // needs an explicit 404 pin instead of axum's 405 method fallback.
        .route(
            "/api/v1/threads/{thread_id}",
            get(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        // #6502: the v1 CBL source comparison POST and the v1 reading-list
        // candidate read are retired; the canonical operations are
        // POST /api/v2/cblSources:compare (#6499) and
        // GET /api/v2/reading-lists/{list_id}/cblCandidates (#6500).
        // The comparison POST overlaps the still-owned
        // GET /api/v1/issue-identity/cbl-sources/{list_id} route, so an explicit
        // tombstone is required to answer 404 instead of 405. The candidates
        // read keeps its own tombstone so both retired v1 operations fail
        // identically on the inner router and the Vercel ingress.
        .route(
            "/api/v1/issue-identity/cbl-sources/compare",
            post(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
        .route(
            "/api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates",
            get(|| async { ApiError::NotFound("Not Found".to_string()) }),
        )
}

/// The legacy `/api/v1/continuity-rules...` surface is retired and returns the
/// Rust JSON 404, but its contract is still published from the
/// `continuity_rules` domain module. No live family mounts it, so the retired
/// aliases family owns the registration instead of the central merge root.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::continuity_rules::list_documentation,
        crate::continuity_rules::create_documentation,
        crate::continuity_rules::get_documentation,
        crate::continuity_rules::update_documentation,
        crate::continuity_rules::delete_documentation,
    ),
    components(schemas(
        crate::continuity_rules::ContinuityRuleRequest,
        crate::continuity_rules::ContinuityRuleResponse,
        crate::continuity_rules::ConvergenceTarget,
    ))
)]
struct RetiredContinuityRulesDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <RetiredContinuityRulesDoc as utoipa::OpenApi>::openapi()
}
