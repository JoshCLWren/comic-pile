//! Canonical stop-reading operations (#6746, building on #6744/#6745).
//!
//! One transactional service behind three reader intents: stop one exact
//! publishing series, abandon the remainder of a personal Reading List, or
//! abandon the downstream branch from a selected anchor issue. Preview is
//! computed server-side from owner-scoped rows (never client graph logic);
//! commit re-derives the scope under the per-reader queue lock, verifies the
//! preview hash, then atomically records durable collection exclusions,
//! queue exclusion, and personal list skips with grouped provenance so the
//! whole operation restores exactly. History, ratings and shared source
//! definitions are never mutated; unread issues are never marked read.

use crate::{auth::AuthenticatedUser, db, queue, queue_exclusions, ApiError, AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ReadingAbandonmentScopeRequest {
    /// `series`, `whole_list`, or `branch`.
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_id: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_issue_id: Option<i32>,
    /// Upgrade protected (shared) series to whole-series stops. Defaults to
    /// protecting shared commitments, matching the preview the reader saw.
    #[serde(default)]
    pub include_protected_series: bool,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ReadingAbandonmentCommitRequest {
    #[serde(flatten)]
    pub scope: ReadingAbandonmentScopeRequest,
    /// Hash from the preview the reader confirmed; a stale scope conflicts.
    pub scope_hash: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingAbandonmentSeriesPreview {
    pub thread_id: i32,
    pub title: String,
    /// `series` (whole publishing series) or `issue` (only listed issues).
    pub scope: String,
    pub unread_issue_count: i32,
    pub protected: bool,
    pub shared_list_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingAbandonmentAffectedList {
    pub id: i32,
    pub name: String,
    pub is_source: bool,
    pub shared_issue_count: i32,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingAbandonmentPreview {
    pub mode: String,
    pub scope_hash: String,
    pub already_excluded: bool,
    pub nothing_to_stop: bool,
    pub series_count: i32,
    pub unread_issue_count: i32,
    pub protected_series_count: i32,
    pub series: Vec<ReadingAbandonmentSeriesPreview>,
    pub affected_lists: Vec<ReadingAbandonmentAffectedList>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingAbandonmentCommitResponse {
    pub operation_id: Option<i32>,
    pub already_excluded: bool,
    pub series_count: i32,
    pub unread_issue_count: i32,
    pub excluded_thread_ids: Vec<i32>,
    pub protected_series_count: i32,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingAbandonmentRestoreResponse {
    pub operation_id: i32,
    pub restored_thread_ids: Vec<i32>,
    pub restored_issue_ids: Vec<i32>,
}

pub(crate) mod load;
pub(crate) mod scope;

use load::{ensure_exclusion, load_scope};

fn bad(detail: &str) -> ApiError {
    ApiError::BadRequest(detail.to_string())
}

/// `POST /api/v2/reading-abandonments/preview`
pub async fn preview(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ReadingAbandonmentScopeRequest>,
) -> Result<Json<ReadingAbandonmentPreview>, ApiError> {
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    let scope = load_scope(&tx, user.id(), &request, false).await?;
    Ok(Json(scope.preview()))
}

/// `POST /api/v2/reading-abandonments`
pub async fn commit(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ReadingAbandonmentCommitRequest>,
) -> Result<Json<ReadingAbandonmentCommitResponse>, ApiError> {
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&tx, user.id()).await?;
    let scope = load_scope(&tx, user.id(), &request.scope, true).await?;
    if request.scope_hash != scope.hash {
        return Err(ApiError::Conflict(
            "Reading scope changed since preview; review the updated summary before confirming"
                .to_string(),
        ));
    }
    if scope.series.is_empty() {
        tx.commit().await.map_err(db::query_error)?;
        return Ok(Json(ReadingAbandonmentCommitResponse {
            operation_id: None,
            already_excluded: scope.already_excluded,
            series_count: 0,
            unread_issue_count: 0,
            excluded_thread_ids: Vec::new(),
            protected_series_count: 0,
        }));
    }

    // Provenance group for list-mode whole-series stops, so the Queue's
    // excluded section can group and restore them as one unit.
    let mut group_id: Option<i32> = None;
    if scope.mode != "series" && scope.series.iter().any(|s| s.scope == "series") {
        let row = tx
            .query_one(
                "INSERT INTO queue_exclusion_groups (user_id, source_kind, source_id, source_name) \
                 VALUES ($1, 'reading_list', $2, $3) RETURNING id",
                &[
                    &user.id(),
                    &scope.list_id.ok_or_else(|| ApiError::Internal("list mode requires list_id".into()))?,
                    &scope.list_name.clone().unwrap_or_default(),
                ],
            )
            .await
            .map_err(db::query_error)?;
        group_id = Some(row.get(0));
    }

    let preview_json =
        serde_json::to_value(scope.preview()).map_err(|e| ApiError::Internal(e.to_string()))?;
    let operation_id: i32 = tx
        .query_one(
            "INSERT INTO reading_abandonment_operations \
                 (user_id, mode, list_id, anchor_issue_id, scope_hash, queue_exclusion_group_id, preview) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
            &[
                &user.id(),
                &scope.mode,
                &scope.list_id,
                &scope.anchor_issue_id,
                &scope.hash,
                &group_id,
                &preview_json,
            ],
        )
        .await
        .map_err(db::query_error)?
        .get(0);

    let mut excluded_thread_ids = Vec::new();
    let mut all_entry_ids: Vec<i32> = Vec::new();
    for target in &scope.series {
        all_entry_ids.extend(target.entry_ids_to_skip.iter().copied());
        if target.scope == "series" {
            let volume = scope.volumes.get(&target.thread_id).cloned().flatten();
            let (exclusion_id, created) = match &volume {
                Some((provider, vol)) => {
                    ensure_exclusion(&tx, user.id(), Some(provider), Some(vol), None, None).await?
                }
                None => {
                    ensure_exclusion(&tx, user.id(), None, None, Some(target.thread_id), None)
                        .await?
                }
            };
            let was_active: bool = tx
                .query_opt(
                    "UPDATE threads SET status = 'excluded', queue_position = 0, \
                            queue_position_is_manual = false, queue_exclusion_group_id = $3 \
                     WHERE user_id = $1 AND id = $2 AND status = 'active' RETURNING true",
                    &[&user.id(), &target.thread_id, &group_id],
                )
                .await
                .map_err(db::query_error)?
                .is_some();
            if was_active {
                excluded_thread_ids.push(target.thread_id);
            }
            let entry_json = serde_json::to_value(&target.entry_ids_to_skip)
                .map_err(|e| ApiError::Internal(e.to_string()))?;
            tx.execute(
                "INSERT INTO reading_abandonment_targets \
                     (operation_id, thread_id, scope, collection_exclusion_id, exclusion_created, was_active_queue, skipped_entry_ids) \
                 VALUES ($1, $2, 'series', $3, $4, $5, $6)",
                &[&operation_id, &target.thread_id, &exclusion_id, &created, &was_active, &entry_json],
            )
            .await
            .map_err(db::query_error)?;
        } else {
            for issue_id in &target.issue_ids {
                let (exclusion_id, created) =
                    ensure_exclusion(&tx, user.id(), None, None, None, Some(*issue_id)).await?;
                let entry_json = serde_json::to_value(&target.entry_ids_to_skip)
                    .map_err(|e| ApiError::Internal(e.to_string()))?;
                tx.execute(
                    "INSERT INTO reading_abandonment_targets \
                         (operation_id, thread_id, issue_id, scope, collection_exclusion_id, exclusion_created, was_active_queue, skipped_entry_ids) \
                     VALUES ($1, $2, $3, 'issue', $4, $5, false, $6)",
                    &[&operation_id, &target.thread_id, issue_id, &exclusion_id, &created, &entry_json],
                )
                .await
                .map_err(db::query_error)?;
            }
        }
    }
    if !all_entry_ids.is_empty() {
        all_entry_ids.sort_unstable();
        all_entry_ids.dedup();
        tx.execute(
            "UPDATE custom_cbl_entries SET skipped = true WHERE id = ANY($1::int[]) AND skipped = false",
            &[&all_entry_ids],
        )
        .await
        .map_err(db::query_error)?;
    }

    queue_exclusions::renormalize_active_queue(&tx, user.id()).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(ReadingAbandonmentCommitResponse {
        operation_id: Some(operation_id),
        already_excluded: scope.already_excluded,
        series_count: scope.series.len() as i32,
        unread_issue_count: scope.unread_count(),
        excluded_thread_ids,
        protected_series_count: scope.protected_count(),
    }))
}

/// `POST /api/v2/reading-abandonments/{operation_id}/restore`
pub async fn restore(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(operation_id): Path<i32>,
) -> Result<Json<ReadingAbandonmentRestoreResponse>, ApiError> {
    if operation_id <= 0 {
        return Err(bad("operation_id must be positive"));
    }
    let mut connection = db::checkout(&state).await?;
    let tx = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&tx, user.id()).await?;
    let op = tx
        .query_opt(
            "SELECT status FROM reading_abandonment_operations \
             WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&operation_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    let Some(op) = op else {
        return Err(ApiError::NotFound(
            "Reading abandonment not found".to_string(),
        ));
    };
    if op.get::<_, String>(0) == "restored" {
        tx.commit().await.map_err(db::query_error)?;
        return Ok(Json(ReadingAbandonmentRestoreResponse {
            operation_id,
            restored_thread_ids: Vec::new(),
            restored_issue_ids: Vec::new(),
        }));
    }
    let target_rows = tx
        .query(
            "SELECT thread_id, issue_id, collection_exclusion_id, exclusion_created, was_active_queue, skipped_entry_ids \
             FROM reading_abandonment_targets WHERE operation_id = $1 ORDER BY id FOR UPDATE",
            &[&operation_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut created_exclusions: Vec<i32> = Vec::new();
    let mut thread_ids_to_restore: Vec<i32> = Vec::new();
    let mut restored_issue_ids: Vec<i32> = Vec::new();
    let mut entry_ids: Vec<i32> = Vec::new();
    for row in &target_rows {
        if row.get::<_, bool>(3) {
            if let Some(id) = row.get::<_, Option<i32>>(2) {
                created_exclusions.push(id);
            }
        }
        if row.get::<_, bool>(4) {
            thread_ids_to_restore.push(row.get(0));
        }
        if let Some(issue_id) = row.get::<_, Option<i32>>(1) {
            restored_issue_ids.push(issue_id);
        }
        let skipped: serde_json::Value = row.get(5);
        if let Some(values) = skipped.as_array() {
            entry_ids.extend(values.iter().filter_map(|v| v.as_i64().map(|n| n as i32)));
        }
    }
    if !created_exclusions.is_empty() {
        tx.execute(
            "DELETE FROM collection_exclusions WHERE user_id = $1 AND id = ANY($2::int[])",
            &[&user.id(), &created_exclusions],
        )
        .await
        .map_err(db::query_error)?;
    }
    if !entry_ids.is_empty() {
        tx.execute(
            "UPDATE custom_cbl_entries e SET skipped = false FROM custom_cbl_lists l \
             WHERE e.list_id = l.id AND l.user_id = $1 AND e.id = ANY($2::int[])",
            &[&user.id(), &entry_ids],
        )
        .await
        .map_err(db::query_error)?;
    }
    let restored_thread_ids = if thread_ids_to_restore.is_empty() {
        Vec::new()
    } else {
        queue_exclusions::restore_locked_excluded_ids(&tx, user.id(), &thread_ids_to_restore)
            .await?
    };
    tx.execute(
        "UPDATE reading_abandonment_operations SET status = 'restored', restored_at = NOW() \
         WHERE id = $1 AND user_id = $2",
        &[&operation_id, &user.id()],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE reading_abandonment_targets SET restored_at = NOW() WHERE operation_id = $1",
        &[&operation_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(Json(ReadingAbandonmentRestoreResponse {
        operation_id,
        restored_thread_ids,
        restored_issue_ids,
    }))
}

/// Documentation-only operations for the canonical stop-reading family.
#[utoipa::path(
    post,
    path = "/api/v2/reading-abandonments/preview",
    tag = "reading-abandonments",
    operation_id = "preview_reading_abandonment",
    request_body = ReadingAbandonmentScopeRequest,
    responses(
        (status = 200, description = "Server-computed stop-reading scope", body = ReadingAbandonmentPreview),
        (status = 400, description = "Invalid mode or target"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Requested series or list not found for this reader")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
fn preview_documentation() {}

#[utoipa::path(
    post,
    path = "/api/v2/reading-abandonments",
    tag = "reading-abandonments",
    operation_id = "commit_reading_abandonment",
    request_body = ReadingAbandonmentCommitRequest,
    responses(
        (status = 200, description = "Committed stop-reading operation", body = ReadingAbandonmentCommitResponse),
        (status = 400, description = "Invalid mode or target"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Requested series or list not found for this reader"),
        (status = 409, description = "Scope changed since preview")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
fn commit_documentation() {}

#[utoipa::path(
    post,
    path = "/api/v2/reading-abandonments/{operation_id}/restore",
    tag = "reading-abandonments",
    operation_id = "restore_reading_abandonment",
    responses(
        (status = 200, description = "Restored stop-reading operation", body = ReadingAbandonmentRestoreResponse),
        (status = 400, description = "Invalid operation id"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Operation not found for this reader")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
fn restore_documentation() {}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(preview_documentation, commit_documentation, restore_documentation),
    components(schemas(
        ReadingAbandonmentScopeRequest,
        ReadingAbandonmentCommitRequest,
        ReadingAbandonmentPreview,
        ReadingAbandonmentSeriesPreview,
        ReadingAbandonmentAffectedList,
        ReadingAbandonmentCommitResponse,
        ReadingAbandonmentRestoreResponse
    ))
)]
pub struct ReadingAbandonmentsApi;
