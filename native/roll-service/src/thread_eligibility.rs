//! Canonical v2 thread reading-eligibility reads (#5976).
//!
//! The blocking explanation is derived from the canonical reading graph, so
//! this module only adds the versioned transport:
//!
//! * `GET  /api/v2/threads/{thread_id}/eligibility`
//! * `POST /api/v2/threads:explainEligibility`
//!
//! The singleton read is owner-scoped: an unknown or foreign thread is a 404,
//! matching the retired v1 action. The batch action is also owner-scoped, but
//! per-thread: it keeps only threads this reader owns, de-duplicates ids in
//! request order, and preserves that order in the response. Cycle handling is
//! inherited from the canonical blocker projection used by both operations.

#![forbid(unsafe_code)]

use crate::{
    auth::AuthenticatedUser,
    db,
    thread_ordering::{
        blocking_details, parse_batch_thread_ids, parse_thread_id, require_owned_thread,
        BatchBlockingExplanationRequest, BatchBlockingExplanationResponse, BlockingDependency,
        BlockingExplanation, OrderedExplanations,
    },
    ApiError, AppState,
};
use axum::{
    extract::{rejection::PathRejection, Path, State},
    Json,
};
use std::collections::HashSet;
use std::sync::Arc;

/// Serve `GET /api/v2/threads/{thread_id}/eligibility`.
pub async fn get_thread_eligibility_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    thread_id: Result<Path<String>, PathRejection>,
) -> Result<Json<BlockingExplanation>, ApiError> {
    let thread_id = parse_thread_id(thread_id)?;
    {
        let connection = db::checkout(&state).await?;
        require_owned_thread(&**connection, user, thread_id).await?;
    }
    let mut details = blocking_details(&state, user, &[thread_id]).await?;
    let (_, explanation) = details
        .pop()
        .ok_or_else(|| ApiError::Internal("Internal Server Error".into()))?;
    Ok(Json(explanation))
}

/// Serve `POST /api/v2/threads:explainEligibility`.
pub async fn explain_eligibility_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    body: axum::body::Bytes,
) -> Result<Json<BatchBlockingExplanationResponse>, ApiError> {
    let requested = parse_batch_thread_ids(&body)?;
    let thread_ids: Vec<i32> = requested
        .iter()
        .filter_map(|id| i32::try_from(*id).ok())
        .collect();
    // Ownership is per-thread: keep only ids owned by this user, preserving
    // request order. Missing/foreign ids are omitted rather than failing the
    // whole batch.
    let owned_ids: Vec<i32> = {
        let connection = db::checkout(&state).await?;
        let rows = connection
            .query(
                "SELECT id FROM threads WHERE id = ANY($1) AND user_id = $2",
                &[&thread_ids, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        let owned: HashSet<i32> = rows.iter().map(|row| row.get(0)).collect();
        thread_ids
            .into_iter()
            .filter(|id| owned.contains(id))
            .collect()
    };
    let details = blocking_details(&state, user, &owned_ids).await?;
    Ok(Json(BatchBlockingExplanationResponse {
        threads: OrderedExplanations(details),
    }))
}

// ---------------------------------------------------------------------------
// OpenAPI documentation
// ---------------------------------------------------------------------------

/// Documentation-only operation for the canonical v2 thread eligibility read.
#[utoipa::path(
    get,
    path = "/api/v2/threads/{thread_id}/eligibility",
    tag = "dependencies",
    operation_id = "thread_eligibility_v2",
    params(("thread_id" = i32, Path, description = "Owned Thread identifier")),
    responses(
        (status = 200, description = "Blocked status and reasons", body = BlockingExplanation),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Thread not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn thread_eligibility_v2_documentation() {}

/// Documentation-only operation for the canonical v2 batch eligibility explanation.
#[utoipa::path(
    post,
    path = "/api/v2/threads:explainEligibility",
    tag = "dependencies",
    operation_id = "threads_explain_eligibility_v2",
    request_body = BatchBlockingExplanationRequest,
    responses(
        (status = 200, description = "Blocking explanations keyed by thread id", body = BatchBlockingExplanationResponse),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn explain_eligibility_v2_documentation() {}

/// Canonical v2 contract fragment for the thread reading-eligibility surface.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        thread_eligibility_v2_documentation,
        explain_eligibility_v2_documentation
    ),
    components(schemas(
        BlockingDependency,
        BlockingExplanation,
        OrderedExplanations,
        BatchBlockingExplanationRequest,
        BatchBlockingExplanationResponse
    ))
)]
pub struct ThreadEligibilityV2Api;

#[cfg(test)]
mod tests {
    use serde_json::Value;

    #[test]
    fn scratch_json_object_key_order() {
        let value: Value = serde_json::from_str("{\"10\":1,\"2\":2}").unwrap();
        let keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, vec!["2".to_string(), "10".to_string()]);
    }

    #[test]
    fn canonical_v2_contract_documents_eligibility_operations() {
        let document: Value = serde_json::to_value(crate::openapi::canonical_openapi())
            .expect("canonical OpenAPI document");
        for (method, path, operation_id) in [
            (
                "get",
                "/api/v2/threads/{thread_id}/eligibility",
                "thread_eligibility_v2",
            ),
            (
                "post",
                "/api/v2/threads:explainEligibility",
                "threads_explain_eligibility_v2",
            ),
        ] {
            assert_eq!(
                document["paths"][path][method]["operationId"], operation_id,
                "{method} {path}"
            );
        }
        for schema in [
            "BlockingDependency",
            "BlockingExplanation",
            "OrderedExplanations",
            "BatchBlockingExplanationRequest",
            "BatchBlockingExplanationResponse",
        ] {
            assert!(
                document["components"]["schemas"].get(schema).is_some(),
                "{schema}"
            );
        }
    }
}
