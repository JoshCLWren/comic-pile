//! V2 thread eligibility / explainEligibility (#5976).
use crate::{
    auth::AuthenticatedUser, db, thread_ordering::{blocking_details, parse_batch_thread_ids},
    ApiError, AppState,
};
use axum::{body::Bytes, extract::{Path, State, rejection::PathRejection}, Json};
use std::{collections::{HashMap, HashSet}, sync::Arc};

fn validation_failed() -> ApiError { ApiError::Validation("Validation failed".into()) }
fn not_found() -> crate::thread_ordering::BlockingExplanation {
    crate::thread_ordering::BlockingExplanation { is_blocked: false, blocking_reasons: vec!["Thread not found".to_string()], blocking_dependencies: vec![] }
}
fn parse_int_text(raw: &str) -> Option<i32> {
    let trimmed = raw.trim(); let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) { return None; }
    trimmed.parse().ok()
}

pub async fn get_thread_eligibility_v2(State(state): State<Arc<AppState>>, user: AuthenticatedUser, thread_id: Result<Path<String>, PathRejection>) -> Result<Json<crate::thread_ordering::BlockingExplanation>, ApiError> {
    let Path(raw_id) = thread_id.map_err(|_| validation_failed())?;
    let thread_id = parse_int_text(&raw_id).ok_or_else(validation_failed)?;
    { let c = db::checkout(state.as_ref()).await?; crate::thread_ordering::require_owned_thread(&**c, user, thread_id).await?; }
    Ok(Json(blocking_details(state.as_ref(), user, &[thread_id]).await?.pop().ok_or_else(|| ApiError::Internal("Internal Server Error".into()))?.1))
}

pub async fn explain_eligibility_v2(State(state): State<Arc<AppState>>, user: AuthenticatedUser, body: Bytes) -> Result<Json<crate::thread_ordering::BatchBlockingExplanationResponse>, ApiError> {
    let requested: Vec<i32> = parse_batch_thread_ids(&body)?.iter().map(|id| i32::try_from(*id).map_err(|_| validation_failed())).collect::<Result<_, _>>()?;
    let owned: HashSet<i32> = { let c = db::checkout(&state).await?; c.query("SELECT id FROM threads WHERE id = ANY($1) AND user_id = $2", &[&requested, &user.id()]).await.map_err(db::query_error)?.into_iter().map(|r| r.get::<_, i32>(0)).collect() };
    let owned_ids: Vec<i32> = requested.iter().copied().filter(|id| owned.contains(id)).collect();
    let detail_map: HashMap<i32, crate::thread_ordering::BlockingExplanation> = if owned_ids.is_empty() { HashMap::new() } else { blocking_details(&state, user, &owned_ids).await?.into_iter().collect() };
    Ok(Json(crate::thread_ordering::BatchBlockingExplanationResponse { threads: crate::thread_ordering::OrderedExplanations(requested.into_iter().map(|id| (id, if owned.contains(&id) { detail_map.get(&id).cloned().unwrap_or_else(not_found) } else { not_found() })).collect()) }))
}
