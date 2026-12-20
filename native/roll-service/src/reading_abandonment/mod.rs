//! Abandon a personal Reading List or one selected downstream branch (#6745).
//!
//! Preview is exact and side-effect free: it names affected series, unread
//! issues, overlapping personal lists and shared commitments. Commit is one
//! reader-locked, atomic operation that reuses the canonical queue-exclusion
//! service, persists grouped intent/provenance and is exactly reversible for
//! future reading only. Reading history, ratings and issues are never removed.

mod scope;
mod store;

use crate::{auth::AuthenticatedUser, db, queue, ApiError, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Hard bound for one abandonment scope.
pub(crate) const MAX_ABANDONMENT_ISSUES: usize = 5000;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AbandonmentRequest {
    /// `whole_list` or `branch`.
    pub mode: String,
    /// Required for `branch`: the active list entry where abandonment starts.
    #[serde(default)]
    pub anchor_issue_id: Option<i32>,
    /// Optional optimistic token from the preview response.
    #[serde(default)]
    pub expected_scope_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SharedCommitment {
    pub kind: String,
    pub id: i32,
    pub name: String,
    pub issue_count: i32,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AffectedList {
    pub id: i32,
    pub name: String,
    pub is_source: bool,
    pub shared_issue_count: i32,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AbandonmentSeriesPreview {
    pub thread_id: i32,
    pub series_title: String,
    /// `series` (whole-series exclusion) or `issue` (protected/shared series).
    pub scope: String,
    pub unread_issue_count: i32,
    pub off_list_issue_count: i32,
    pub issue_ids: Vec<i32>,
    /// Issues that receive a durable collection exclusion.
    pub excluded_issue_ids: Vec<i32>,
    /// Shared issues kept readable for another commitment.
    pub protected_issue_ids: Vec<i32>,
    pub list_entry_ids: Vec<i32>,
    pub shared_commitments: Vec<SharedCommitment>,
    pub protected: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AbandonmentPreview {
    pub list_id: i32,
    pub list_name: String,
    pub mode: String,
    pub anchor_issue_id: Option<i32>,
    pub scope_hash: String,
    /// True when this whole-list End would discard an unstarted personal
    /// adoption instead of creating a reversible stop.
    pub discards_unstarted_adoption: bool,
    pub affected_series_count: i32,
    pub unread_issue_count: i32,
    pub whole_series_count: i32,
    pub issue_scoped_count: i32,
    pub protected_series_count: i32,
    /// Shared unread issues intentionally kept readable for another commitment.
    pub protected_issue_count: i32,
    /// Downstream obligations reachable through dependency edges that are
    /// protected rather than abandoned because they belong to another series.
    pub reachable_issue_count: i32,
    /// Exact downstream issues reachable through dependency edges but protected
    /// because they belong to another series or commitment.
    pub reachable_issue_ids: Vec<i32>,
    pub affected_personal_lists: Vec<AffectedList>,
    pub shared_commitments: Vec<SharedCommitment>,
    pub series: Vec<AbandonmentSeriesPreview>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct AbandonmentOperation {
    pub id: i32,
    pub list_id: i32,
    pub mode: String,
    pub anchor_issue_id: Option<i32>,
    pub status: String,
    pub scope_hash: String,
    pub queue_exclusion_group_id: Option<i32>,
    pub created_at: String,
    pub restored_at: Option<String>,
    /// True when a retry found the durable result instead of writing again.
    pub idempotent: bool,
    pub excluded_thread_ids: Vec<i32>,
    pub excluded_issue_ids: Vec<i32>,
    pub skipped_entry_ids: Vec<i32>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AbandonmentOperationList {
    pub operations: Vec<AbandonmentOperation>,
}

fn preview_from_scope(
    list_id: i32,
    list_name: String,
    scope: scope::ComputedScope,
) -> AbandonmentPreview {
    AbandonmentPreview {
        list_id,
        list_name,
        affected_series_count: scope.series.len() as i32,
        unread_issue_count: scope.unread_issue_count(),
        whole_series_count: scope.whole_series_count(),
        issue_scoped_count: scope.issue_scoped_count(),
        protected_series_count: scope.protected_series_count(),
        protected_issue_count: scope.protected_issue_count(),
        reachable_issue_count: scope.reachable_issue_ids.len() as i32,
        reachable_issue_ids: scope.reachable_issue_ids,
        affected_personal_lists: scope
            .affected_lists
            .into_iter()
            .map(|list| AffectedList {
                id: list.id,
                name: list.name,
                is_source: list.is_source,
                shared_issue_count: list.shared_issue_count,
            })
            .collect(),
        shared_commitments: scope
            .shared_commitments
            .into_iter()
            .map(|commitment| SharedCommitment {
                kind: commitment.kind,
                id: commitment.id,
                name: commitment.name,
                issue_count: commitment.issue_count,
            })
            .collect(),
        series: scope
            .series
            .into_iter()
            .map(|series| AbandonmentSeriesPreview {
                thread_id: series.thread_id,
                series_title: series.series_title,
                scope: series.scope,
                unread_issue_count: series.issue_ids.len() as i32,
                off_list_issue_count: series.off_list_issue_count,
                issue_ids: series.issue_ids,
                excluded_issue_ids: series.excluded_issue_ids,
                protected_issue_ids: series.protected_issue_ids,
                list_entry_ids: series.list_entry_ids,
                shared_commitments: series
                    .shared_commitments
                    .into_iter()
                    .map(|commitment| SharedCommitment {
                        kind: commitment.kind,
                        id: commitment.id,
                        name: commitment.name,
                        issue_count: commitment.issue_count,
                    })
                    .collect(),
                protected: series.protected,
            })
            .collect(),
        mode: scope.mode,
        anchor_issue_id: scope.anchor_issue_id,
        scope_hash: scope.scope_hash,
        discards_unstarted_adoption: scope.discards_unstarted_adoption,
    }
}

/// Preview abandoning a Reading List or one selected downstream branch.
#[utoipa::path(
    post,
    path = "/api/v2/reading-lists/{list_id}/abandonment-previews",
    operation_id = "reading_list_abandonment_preview",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned Reading List identifier")),
    request_body = AbandonmentRequest,
    responses(
        (status = 200, description = "Exact abandonment scope", body = AbandonmentPreview),
        (status = 400, description = "Invalid mode or anchor"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found for this reader")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn preview_abandonment(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
    Json(request): Json<AbandonmentRequest>,
) -> Result<Json<AbandonmentPreview>, ApiError> {
    if list_id <= 0 {
        return Err(ApiError::NotFound("Reading List not found".to_string()));
    }
    let mut connection = db::checkout(&state).await?;
    let transaction = connection.transaction().await.map_err(db::query_error)?;
    let (list, scope) = store::preview(&transaction, user, list_id, &request).await?;
    transaction.commit().await.map_err(db::query_error)?;
    Ok(Json(preview_from_scope(list.id, list.name, scope)))
}

/// Commit one atomic Reading List abandonment.
///
/// Unstarted personal adoptions are discarded (204). Started adoptions, branch
/// Ends, and manual lists create a reversible stop (200).
#[utoipa::path(
    post,
    path = "/api/v2/reading-lists/{list_id}/abandonments",
    operation_id = "reading_list_abandonment_commit",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned Reading List identifier")),
    request_body = AbandonmentRequest,
    responses(
        (status = 200, description = "Durable abandonment operation", body = AbandonmentOperation),
        (status = 204, description = "Unstarted personal adoption discarded"),
        (status = 400, description = "Invalid mode or anchor"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found for this reader"),
        (status = 409, description = "Stale preview")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn commit_abandonment(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
    Json(request): Json<AbandonmentRequest>,
) -> Result<axum::response::Response, ApiError> {
    if list_id <= 0 {
        return Err(ApiError::NotFound("Reading List not found".to_string()));
    }
    let mut connection = db::checkout(&state).await?;
    let transaction = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&transaction, user.id()).await?;
    let outcome = store::commit(&transaction, user, list_id, &request).await?;
    transaction.commit().await.map_err(db::query_error)?;
    match outcome {
        store::CommitOutcome::Reversible(operation) => Ok(Json(*operation).into_response()),
        store::CommitOutcome::Discarded => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

/// List abandonment operations for one owned Reading List, newest first.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/abandonments",
    operation_id = "reading_list_abandonments_list",
    tag = "reading-lists",
    params(("list_id" = i32, Path, description = "Owned Reading List identifier")),
    responses(
        (status = 200, description = "Abandonments newest first", body = AbandonmentOperationList),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found for this reader")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn list_abandonments(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<AbandonmentOperationList>, ApiError> {
    if list_id <= 0 {
        return Err(ApiError::NotFound("Reading List not found".to_string()));
    }
    let mut connection = db::checkout(&state).await?;
    let transaction = connection.transaction().await.map_err(db::query_error)?;
    let operations = store::list_operations(&transaction, user.id(), list_id).await?;
    transaction.commit().await.map_err(db::query_error)?;
    Ok(Json(AbandonmentOperationList { operations }))
}

/// Restore an abandoned Reading List or branch for future reading.
#[utoipa::path(
    delete,
    path = "/api/v2/reading-lists/{list_id}/abandonments/{operation_id}",
    operation_id = "reading_list_abandonment_restore",
    tag = "reading-lists",
    params(
        ("list_id" = i32, Path, description = "Owned Reading List identifier"),
        ("operation_id" = i32, Path, description = "Owned abandonment operation identifier")
    ),
    responses(
        (status = 200, description = "Restored operation (idempotent on retry)", body = AbandonmentOperation),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Abandonment not found for this reader"),
        (status = 409, description = "Restored participation conflicts with current reading order; nothing changed")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn restore_abandonment(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path((list_id, operation_id)): Path<(i32, i32)>,
) -> Result<Json<AbandonmentOperation>, ApiError> {
    if list_id <= 0 || operation_id <= 0 {
        return Err(ApiError::NotFound("Abandonment not found".to_string()));
    }
    let mut connection = db::checkout(&state).await?;
    let transaction = connection.transaction().await.map_err(db::query_error)?;
    queue::lock_queue(&transaction, user.id()).await?;
    let operation = store::restore(&transaction, user, list_id, operation_id).await?;
    transaction.commit().await.map_err(db::query_error)?;
    Ok(Json(operation))
}

/// The Reading List abandonment operations, registered from their handlers (#6759).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(preview_abandonment))
        .routes(utoipa_axum::routes!(commit_abandonment))
        .routes(utoipa_axum::routes!(list_abandonments))
        .routes(utoipa_axum::routes!(restore_abandonment))
}

#[cfg(test)]
mod tests {
    #[test]
    fn abandonment_operations_are_registered_from_their_handlers() {
        let doc = serde_json::to_value(super::contract_routes().into_openapi()).unwrap();
        let mut operations = Vec::new();
        for (path, item) in doc["paths"].as_object().unwrap() {
            for (method, operation) in item.as_object().unwrap() {
                assert_eq!(operation["tags"][0], "reading-lists", "{method} {path}");
                assert!(operation["security"][0].get("HTTPBearer").is_some());
                operations.push(format!(
                    "{method} {path} {}",
                    operation["operationId"].as_str().unwrap()
                ));
            }
        }
        operations.sort();
        assert_eq!(
            operations,
            [
                "delete /api/v2/reading-lists/{list_id}/abandonments/{operation_id} reading_list_abandonment_restore",
                "get /api/v2/reading-lists/{list_id}/abandonments reading_list_abandonments_list",
                "post /api/v2/reading-lists/{list_id}/abandonment-previews reading_list_abandonment_preview",
                "post /api/v2/reading-lists/{list_id}/abandonments reading_list_abandonment_commit",
            ]
        );
    }
}
