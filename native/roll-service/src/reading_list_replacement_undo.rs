//! Server-owned replacement Undo availability for one Reading List.
//!
//! A committed replacement leaves a list-only snapshot. The editor asks this
//! module whether that snapshot is still the list's current state, so Undo
//! survives a navigation or a full page reload instead of living only in the
//! browser's query cache (#6333).

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use std::sync::Arc;

/// The current reversible replacement for one Reading List.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
pub struct ReplacementUndoAvailability {
    pub snapshot_id: i32,
    /// Version token the Undo body must echo as `expected_updated_at`.
    pub expected_updated_at: String,
    pub source_list_id: i32,
    pub source_label: String,
}

/// Load the latest un-undone replacement snapshot that still matches the
/// list's current version. Callers must already have checked list ownership.
pub(crate) async fn current_undo_snapshot(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    list_id: i32,
) -> Result<Option<ReplacementUndoAvailability>, ApiError> {
    let row = conn
        .query_opt(
            r#"
            SELECT s.id, s.after_state_json->>'updated_at', s.source_list_id,
                   COALESCE(sl.name, '')
            FROM custom_cbl_replacement_snapshots s
            JOIN custom_cbl_lists l ON l.id = s.list_id AND l.user_id = s.user_id
            LEFT JOIN cbl_source_lists sl ON sl.id = s.source_list_id
            WHERE s.user_id = $1 AND s.list_id = $2 AND s.undone_at IS NULL
              AND s.after_state_json->>'updated_at' IS NOT NULL
              AND (s.after_state_json->>'updated_at')::timestamptz = l.updated_at
            ORDER BY s.id DESC
            LIMIT 1
            "#,
            &[&user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| ReplacementUndoAvailability {
        snapshot_id: row.get(0),
        expected_updated_at: row.get(1),
        source_list_id: row.get(2),
        source_label: row.get(3),
    }))
}

/// `GET /api/v2/reading-lists/{list_id}/replacements:undo/availability`
///
/// Returns the current available replacement undo snapshot for an explicit
/// owned Reading List, if one exists and matches the list's current version.
/// Returns 404 if the list is not found or no reversible replacement exists.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/replacements:undo/availability",
    tag = "reading-lists",
    operation_id = "replacement_undo_availability",
    params(("list_id" = i32, Path, description = "Explicit owned Reading List id")),
    responses(
        (status = 200, description = "Available undo snapshot", body = ReplacementUndoAvailability),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Reading List not found or no available undo"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_replacement_undo_availability(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<ReplacementUndoAvailability>, ApiError> {
    let conn = db::checkout(&state).await?;
    // Verify ownership and that the list exists.
    let _row = conn
        .query_opt(
            "SELECT 1 FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound(format!("Reading List {list_id} not found")))?;

    let availability = current_undo_snapshot(&conn, user.id(), list_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("No available replacement undo".into()))?;

    Ok(Json(availability))
}

/// OpenAPI document for the replacement Undo availability read.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(get_replacement_undo_availability),
    components(schemas(ReplacementUndoAvailability))
)]
pub(crate) struct ReplacementUndoAvailabilityApi;
