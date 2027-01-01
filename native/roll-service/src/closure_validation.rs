use crate::{
    auth::AuthenticatedUser,
    request_phase::{timed, Phase},
    ApiError, AppState,
};
use axum::http::StatusCode;
use deadpool_postgres::{Object, PoolError, TimeoutType};
use std::time::{Duration, Instant};
use tokio_postgres::{types::ToSql, Row};
use tokio::time::timeout;

/// Validates that issue #78385 (Doctor Strange, Sorcerer Supreme) can be closed
/// according to the closure-critical acceptance contract.
pub async fn validate_closure_78385(state: &AppState, user: AuthenticatedUser) -> Result<(), ApiError> {
    // 1. Verify issue exists and is in a closable state
    let connection = timeout(state.request_timeout, state.checkout()).await?;
    let row = connection
        .query("SELECT status FROM issues WHERE id = 78385", &[])
        .await?
        .get(0)
        .await?;
    
    let status: String = row.try_get(0)?;
    if status != "active" {
        return Err(ApiError::Internal("Issue must be active to close".to_string()));
    }

    // 2. Verify all prerequisite issues are resolved
    let prerequisites = vec![2249, 2250, 2251, 2252]; // Doctor Strange issues 47-52
    for issue_id in prerequisites {
        let row = connection
            .query("SELECT status FROM issues WHERE id = $1", &[&issue_id])
            .await?;
        let status: Option<String> = row.get(0).await?;
        let status = status.ok_or_else(|| ApiError::Internal(format!("Issue {} not found", issue_id)))?;
        if status != "resolved" {
            return Err(ApiError::Internal(format!("Prerequisite issue {} must be resolved", issue_id)));
        }
    }

    // 3. Verify reading plan validity
    let reading_plan = state.reading_plans.get(&78385).ok_or_else(|| {
        ApiError::Internal("Reading plan for issue 78385 not found".to_string())
    })?;
    
    // Check that all issues in the plan are resolved
    for issue_id in reading_plan.issues.iter() {
        let row = connection
            .query("SELECT status FROM issues WHERE id = $1", &[&issue_id])
            .await?;
        let status: Option<String> = row.get(0).await?;
        let status = status.ok_or_else(|| ApiError::Internal(format!("Issue {} not found", issue_id)))?;
        if status != "resolved" {
            return Err(ApiError::Internal(format!("Issue {} in reading plan must be resolved", issue_id)));
        }
    }

    // 4. Verify user ownership
    let thread = state.threads.get(&user.id()).ok_or_else(|| {
        ApiError::Internal("User has no associated thread".to_string())
    })?;
    
    if thread.issue_id != 78385 {
        return Err(ApiError::Internal("User must own the thread to close issue".to_string()));
    }

    Ok(())
}