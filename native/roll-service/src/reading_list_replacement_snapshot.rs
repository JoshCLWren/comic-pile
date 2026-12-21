//! #6436: owner-scoped lookup for the latest reversible Reading List replacement.
//!
//! The replacement commit stores a list-only before-state snapshot, but the
//! editor loses the in-memory undo token on reload/cache eviction. This read
//! exposes only the newest un-undone snapshot that can still be applied to the
//! list's current version, so clients can offer Undo only when the server would
//! actually accept it.
//!
//! #7631: "no reversible snapshot" is an ordinary empty answer, not a missing
//! resource. The list exists and the reader owns it, so the response is 200
//! with a null snapshot; only a missing or foreign list is 404.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ReplacementSnapshotLatestResponse {
    pub snapshot_id: i32,
    /// The list version the replacement wrote; send back as `expected_updated_at`.
    pub expected_updated_at: String,
    /// Display label of the source CBL that produced this replacement.
    pub source_label: String,
}

fn list_not_found(list_id: i32) -> ApiError {
    ApiError::with_status(
        StatusCode::NOT_FOUND,
        format!("Reading List {list_id} not found"),
    )
}

/// `GET /api/v2/reading-lists/{list_id}/replacement-snapshots/latest`
///
/// Returns the newest un-undone replacement snapshot only when it still applies
/// to the list's current version. No snapshot yet, a completed Undo, or a later
/// save all answer 200 with `null`; only a missing or foreign-owned Reading List
/// answers 404.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/replacement-snapshots/latest",
    tag = "reading-lists",
    operation_id = "replacement_snapshot_latest",
    params(("list_id" = i32, Path, description = "Explicit owned Reading List id")),
    responses(
        (status = 200, description = "Latest reversible replacement snapshot, or null when none applies", body = Option<ReplacementSnapshotLatestResponse>),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Reading List not found"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_latest_replacement_snapshot(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<Option<ReplacementSnapshotLatestResponse>>, ApiError> {
    let connection = db::checkout(&state).await?;
    let row = db::query_one_optional(
        &state,
        connection,
        r#"
            SELECT l.updated_at::text AS current_updated_at,
                   s.id AS snapshot_id,
                   state.updated_at::text AS written_version,
                   cbl.name AS source_label
            FROM custom_cbl_lists l
            LEFT JOIN LATERAL (
                SELECT snapshot.id, snapshot.source_list_id
                FROM custom_cbl_replacement_snapshots snapshot
                WHERE snapshot.list_id = l.id
                  AND snapshot.user_id = l.user_id
                  AND snapshot.undone_at IS NULL
                ORDER BY snapshot.id DESC
                LIMIT 1
            ) s ON true
            LEFT JOIN cbl_replacement_states state
              ON state.snapshot_id = s.id AND state.side = 'after'
            LEFT JOIN cbl_source_lists cbl ON cbl.id = s.source_list_id
            WHERE l.id = $1
              AND l.user_id = $2
            "#,
        &[&list_id, &user.id()],
    )
    .await?
    .ok_or_else(|| list_not_found(list_id))?;

    let current_updated_at: String = row.get(0);
    let snapshot_id: Option<i32> = row.get(1);
    let written_version: Option<String> = row.get(2);
    let source_label: Option<String> = row.get(3);

    // A snapshot that no longer matches the list's current version is not
    // reversible; the server rejects applying it, so do not offer it.
    match (snapshot_id, written_version, source_label) {
        (Some(snapshot_id), Some(expected_updated_at), Some(source_label))
            if expected_updated_at == current_updated_at =>
        {
            Ok(Json(Some(ReplacementSnapshotLatestResponse {
                snapshot_id,
                expected_updated_at,
                source_label,
            })))
        }
        _ => Ok(Json(None)),
    }
}

/// The replacement-snapshot operations, registered from their handlers (#6759).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(get_latest_replacement_snapshot))
}
