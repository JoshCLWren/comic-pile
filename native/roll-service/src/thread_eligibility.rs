use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::Json;

use crate::auth::AuthenticatedUser;
use crate::db;
use crate::thread_ordering::{
    blocking_details, parse_batch_thread_ids, parse_int_text, require_owned_thread,
    validation_failed, BatchBlockingExplanationRequest, BatchBlockingExplanationResponse,
    BlockingExplanation, OrderedExplanations,
};
use crate::{ApiError, AppState};

fn not_found_explanation() -> BlockingExplanation {
    BlockingExplanation {
        is_blocked: false,
        blocking_reasons: vec!["Thread not found".to_string()],
        blocking_dependencies: vec![],
    }
}

/// `GET /api/v2/threads/{thread_id}/eligibility` (#5976).
pub async fn get_thread_eligibility_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    thread_id: Result<Path<String>, PathRejection>,
) -> Result<Json<BlockingExplanation>, ApiError> {
    let Path(raw_id) = thread_id.map_err(|_| validation_failed())?;
    let thread_id = parse_int_text(&raw_id).ok_or_else(validation_failed)?;
    {
        let connection = db::checkout(state.as_ref()).await?;
        require_owned_thread(&**connection, user, thread_id).await?;
    }
    let (_, explanation) = blocking_details(state.as_ref(), user, &[thread_id])
        .await?
        .pop()
        .ok_or_else(|| ApiError::Internal("Internal Server Error".into()))?;
    Ok(Json(explanation))
}

/// `POST /api/v2/threads:explainEligibility` (#5976).
pub async fn explain_eligibility_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    body: axum::body::Bytes,
) -> Result<Json<BatchBlockingExplanationResponse>, ApiError> {
    let requested = parse_batch_thread_ids(&body)?;
    let mut requested_i32: Vec<i32> = Vec::with_capacity(requested.len());
    for id in &requested {
        requested_i32.push(i32::try_from(*id).map_err(|_| validation_failed())?);
    }
    let owned: HashSet<i32> = {
        let connection = db::checkout(&state).await?;
        let rows = connection
            .query(
                "SELECT id FROM threads WHERE id = ANY($1) AND user_id = $2",
                &[&requested_i32, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        rows.into_iter().map(|row| row.get::<_, i32>(0)).collect()
    };
    let owned_ids: Vec<i32> = requested_i32
        .iter()
        .copied()
        .filter(|id| owned.contains(id))
        .collect();
    let detail_map: HashMap<i32, BlockingExplanation> = if owned_ids.is_empty() {
        HashMap::new()
    } else {
        blocking_details(&state, user, &owned_ids)
            .await?
            .into_iter()
            .collect()
    };
    let mut out = Vec::with_capacity(requested_i32.len());
    for id in requested_i32 {
        let explanation = if owned.contains(&id) {
            detail_map
                .get(&id)
                .cloned()
                .unwrap_or_else(not_found_explanation)
        } else {
            not_found_explanation()
        };
        out.push((id, explanation));
    }
    Ok(Json(BatchBlockingExplanationResponse {
        threads: OrderedExplanations(out),
    }))
}

#[utoipa::path(get, path = "/api/v2/threads/{thread_id}/eligibility", tag = "dependencies", operation_id = "thread_eligibility",
    description = "Return the canonical blocked state and blocking reasons for an owned thread. Unknown or foreign threads are indistinguishable 404s.",
    params(("thread_id" = i32, Path, description = "Owned Thread identifier")),
    responses((status = 200, description = "Blocked status and reasons", body = BlockingExplanation), (status = 401, description = "Not authenticated"), (status = 404, description = "Thread not found"), (status = 422, description = "Request validation failed"), (status = 503, description = "Database temporarily unavailable")),
    security(("HTTPBearer" = [])))]
#[allow(dead_code)]
pub fn thread_eligibility_v2_documentation() {}

#[utoipa::path(post, path = "/api/v2/threads:explainEligibility", tag = "dependencies", operation_id = "threads_explain_eligibility",
    description = "Return ordered blocking explanations for up to five hundred thread ids. Deduplicates ids, preserves request order, and returns per-thread ownership failures as not-found results.",
    request_body = BatchBlockingExplanationRequest,
    responses((status = 200, description = "Blocking explanations keyed by thread id", body = BatchBlockingExplanationResponse), (status = 401, description = "Not authenticated"), (status = 422, description = "Request validation failed"), (status = 503, description = "Database temporarily unavailable")),
    security(("HTTPBearer" = [])))]
#[allow(dead_code)]
pub fn explain_eligibility_v2_documentation() {}
