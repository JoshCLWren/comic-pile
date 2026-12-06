//! Canonical v2 thread eligibility and blocking-explanation surface (#5976).

use crate::thread_ordering::{
    parse_batch_thread_ids, parse_thread_id, require_owned_thread, validation_failed,
    blocking_details, BlockingExplanation, OrderedExplanations, BatchBlockingExplanationResponse,
};
use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use axum::body::Bytes;
use axum::extract::rejection::PathRejection;
use std::sync::Arc;
use utoipa::OpenApi;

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
    body: Bytes,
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
        let owned: std::collections::HashSet<i32> = rows.iter().map(|row| row.get(0)).collect();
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
    request_body = crate::thread_ordering::BatchBlockingExplanationRequest,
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

#[derive(OpenApi)]
#[openapi(
    paths(
        thread_eligibility_v2_documentation,
        explain_eligibility_v2_documentation
    ),
    components(schemas(
        BlockingExplanation,
        OrderedExplanations,
        BatchBlockingExplanationResponse
    )),
    modifiers(&ThreadEligibilitySecurityAddon)
)]
pub struct ThreadEligibilityApi;

struct ThreadEligibilitySecurityAddon;
impl utoipa::Modify for ThreadEligibilitySecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}

