//! Owner-approved relink for Reading Plans whose source set is ambiguous.

use crate::reading_plan_recovery::{PlanRelinkRequest, PlanRelinkResult, QUEUE_LOCK_NAMESPACE};
use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use std::collections::BTreeSet;
use std::sync::Arc;

/// `POST /api/v2/continuity-plans/{plan_id}/recovery`
///
/// Adds new provenance for a deliberately chosen list. Never mutates the Plan
/// snapshot, membership, issue identities, reading events or ratings.
pub async fn relink(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(plan_id): Path<i32>,
    Json(request): Json<PlanRelinkRequest>,
) -> Result<Json<PlanRelinkResult>, ApiError> {
    if !request.confirm {
        return Err(ApiError::BadRequest(
            "Preview and confirm the Reading List before relinking".to_string(),
        ));
    }
    let mut conn = db::checkout(&state).await?;
    let tx = conn
        .build_transaction()
        .start()
        .await
        .map_err(db::query_error)?;
    tx.execute(
        "SELECT pg_advisory_xact_lock($1,$2)",
        &[&QUEUE_LOCK_NAMESPACE, &user.id()],
    )
    .await
    .map_err(db::query_error)?;
    let plan = tx
        .query_opt(
            "SELECT updated_at::text FROM continuity_plans WHERE id=$1 AND user_id=$2 FOR UPDATE",
            &[&plan_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading Plan not found".to_string()))?;
    let updated_at: String = plan.get(0);
    if updated_at != request.expected_plan_updated_at {
        return Err(ApiError::Conflict(
            "Reading Plan changed; refresh the repair preview".to_string(),
        ));
    }
    let list = tx
        .query_opt(
            "SELECT updated_at::text FROM custom_cbl_lists WHERE id=$1 AND user_id=$2 FOR UPDATE",
            &[&request.list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let list_updated_at: String = list.get(0);
    if list_updated_at != request.expected_list_updated_at {
        return Err(ApiError::Conflict(
            "Reading List changed; refresh the repair preview".to_string(),
        ));
    }
    let source_rows = tx
        .query(
            "SELECT custom_cbl_list_id FROM reading_plan_sources WHERE plan_id=$1",
            &[&plan_id],
        )
        .await
        .map_err(db::query_error)?;
    let linked: BTreeSet<i32> = source_rows
        .iter()
        .filter_map(|row| row.get::<_, Option<i32>>(0))
        .collect();
    let already_authoritative = linked.len() == 1 && linked.contains(&request.list_id);
    if already_authoritative {
        tx.rollback().await.map_err(db::query_error)?;
        return Ok(Json(PlanRelinkResult {
            plan_id,
            list_id: request.list_id,
            status: "already_linked".to_string(),
        }));
    }
    if !linked.is_empty() {
        // An explicit owner-approved source decision (#6394) supersedes prior
        // authoritative sources instead of refusing to resolve an ambiguous
        // Plan. The chosen Reading List was already ownership-checked and locked
        // above, and the confirmation guard ran before any write.
        tx.execute(
            "DELETE FROM reading_plan_sources
              WHERE plan_id=$1 AND custom_cbl_list_id IS NOT NULL AND custom_cbl_list_id <> $2",
            &[&plan_id, &request.list_id],
        )
        .await
        .map_err(db::query_error)?;
    }

    let source_path = format!("custom-cbl:{}", request.list_id);
    // A legacy deleted source may retain the exact path with a NULL FK.
    let existing = tx
        .query_opt(
            "SELECT custom_cbl_list_id FROM reading_plan_sources WHERE plan_id=$1 AND raw_source_path=$2",
            &[&plan_id, &source_path],
        )
        .await
        .map_err(db::query_error)?;
    let chosen_recorded = match &existing {
        Some(row) => row.get::<_, Option<i32>>(0) == Some(request.list_id),
        None => false,
    };
    if !chosen_recorded {
        if existing.is_some() {
            tx.execute(
                "UPDATE reading_plan_sources SET custom_cbl_list_id=$1
             WHERE plan_id=$2 AND raw_source_path=$3",
                &[&request.list_id, &plan_id, &source_path],
            )
            .await
            .map_err(db::query_error)?;
        } else {
            tx.execute(
                "INSERT INTO reading_plan_sources (plan_id,raw_source_path,custom_cbl_list_id,recorded_at)
                 VALUES ($1,$2,$3,NOW())",
                &[&plan_id, &source_path, &request.list_id],
            )
            .await
            .map_err(db::query_error)?;
        }
    }
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(PlanRelinkResult {
        plan_id,
        list_id: request.list_id,
        status: "relinked".to_string(),
    }))
}
