//! #6333: durable lookup of the one replacement Undo token still valid for an
//! owned Reading List.
//!
//! The editor used to keep the Undo token only in an in-memory TanStack cache
//! entry, so a reload or a route remount after cache collection lost an
//! affordance whose server snapshot still existed. This owner-scoped read
//! exposes exactly the snapshot the last replacement wrote, so the editor can
//! restore Undo from durable state. A newer save advances the list version and
//! a consumed Undo marks the snapshot undone; both stop this lookup from
//! returning a token, so a stale snapshot can never be offered.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The one replacement Undo token still valid for an owned Reading List.
///
/// `expected_updated_at` is the list version that replacement wrote; a later
/// save advances it and this lookup stops returning a snapshot.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ReplacementUndoSnapshotResponse {
    pub target_list_id: i32,
    pub snapshot_id: i32,
    pub expected_updated_at: String,
    /// Display label of the global CBL the last replacement came from.
    pub source_label: String,
}

/// `GET /api/v2/reading-lists/{list_id}/replacement-snapshots/latest`
///
/// Owner-scoped lookup of the newest un-undone replacement snapshot for one
/// exact Reading List. Only the snapshot the last replacement wrote is
/// returned; a newer save advances the list version and this lookup reports no
/// reversible snapshot.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/replacement-snapshots/latest",
    tag = "reading-lists",
    operation_id = "replacement_undo_snapshot",
    params(("list_id" = i32, Path, description = "Explicit owned Reading List id")),
    responses(
        (status = 200, description = "Latest reversible replacement snapshot", body = ReplacementUndoSnapshotResponse),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Reading List or reversible snapshot not found"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn latest_replacement_snapshot(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<ReplacementUndoSnapshotResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let row = conn
        .query_opt(
            r#"
            SELECT l.updated_at::text,
                   s.id,
                   s.after_state_json->>'updated_at',
                   csl.name
            FROM custom_cbl_lists l
            LEFT JOIN LATERAL (
                SELECT id, after_state_json, source_list_id
                FROM custom_cbl_replacement_snapshots
                WHERE user_id = $2 AND list_id = $1 AND undone_at IS NULL
                ORDER BY id DESC
                LIMIT 1
            ) s ON TRUE
            LEFT JOIN cbl_source_lists csl ON csl.id = s.source_list_id
            WHERE l.id = $1 AND l.user_id = $2
            "#,
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound(format!("Reading List {list_id} not found")))?;
    let current_updated_at: String = row.get(0);
    let snapshot_id: Option<i32> = row.get(1);
    let expected_updated_at: Option<String> = row.get(2);
    // Only the exact list version the replacement wrote is reversible. A newer
    // save advances `updated_at`, and a deleted list has no row at all, so both
    // clear the affordance without any extra client bookkeeping.
    let (Some(snapshot_id), Some(expected_updated_at)) = (snapshot_id, expected_updated_at) else {
        return Err(ApiError::NotFound(format!(
            "No reversible replacement snapshot for Reading List {list_id}"
        )));
    };
    if expected_updated_at != current_updated_at {
        return Err(ApiError::NotFound(format!(
            "No reversible replacement snapshot for Reading List {list_id}"
        )));
    }
    let source_label = row
        .get::<_, Option<String>>(3)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "a replaced CBL".to_string());
    Ok(Json(ReplacementUndoSnapshotResponse {
        target_list_id: list_id,
        snapshot_id,
        expected_updated_at,
        source_label,
    }))
}

/// OpenAPI document for the durable replacement Undo snapshot read.
#[derive(utoipa::OpenApi)]
#[openapi(
    info(title = "Reading List replacement snapshot", version = "1.0.0"),
    paths(latest_replacement_snapshot),
    components(schemas(ReplacementUndoSnapshotResponse)),
    modifiers(&SnapshotSecurityAddon)
)]
pub(crate) struct ReadingListReplacementSnapshotApi;

struct SnapshotSecurityAddon;

impl utoipa::Modify for SnapshotSecurityAddon {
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
