//! #6436: owner-scoped lookup for the latest reversible Reading List replacement.
//!
//! The replacement commit stores a list-only before-state snapshot, but the
//! editor loses the in-memory undo token on reload/cache eviction. This read
//! exposes only the newest un-undone snapshot that can still be applied to the
//! list's current version, so clients can offer Undo only when the server would
//! actually accept it.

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

fn not_found(list_id: i32) -> ApiError {
    ApiError::with_status(
        StatusCode::NOT_FOUND,
        format!("No reversible replacement snapshot for Reading List {list_id}"),
    )
}

/// `GET /api/v2/reading-lists/{list_id}/replacement-snapshots/latest`
///
/// Returns the newest un-undone replacement snapshot only when it still applies
/// to the list's current version. A later save, completed Undo, missing list, or
/// foreign owner all resolve to 404.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/replacement-snapshots/latest",
    tag = "reading-lists",
    operation_id = "replacement_snapshot_latest",
    params(("list_id" = i32, Path, description = "Explicit owned Reading List id")),
    responses(
        (status = 200, description = "Latest reversible replacement snapshot", body = ReplacementSnapshotLatestResponse),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Reading List or reversible snapshot not found"),
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_latest_replacement_snapshot(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(list_id): Path<i32>,
) -> Result<Json<ReplacementSnapshotLatestResponse>, ApiError> {
    let connection = db::checkout(&state).await?;
    let row = db::query_one_optional(
        &state,
        connection,
        r#"
        SELECT s.id,
               s.after_state_json ->> 'updated_at' AS written_version,
               cbl.name,
               l.updated_at::text AS current_updated_at
        FROM custom_cbl_lists l
        JOIN custom_cbl_replacement_snapshots s
          ON s.list_id = l.id AND s.user_id = l.user_id
        JOIN cbl_source_lists cbl ON cbl.id = s.source_list_id
        WHERE l.id = $1
          AND l.user_id = $2
          AND s.undone_at IS NULL
        ORDER BY s.id DESC
        LIMIT 1
        "#,
        &[&list_id, &user.id()],
    )
    .await?
    .ok_or_else(|| not_found(list_id))?;

    let snapshot_id: i32 = row.get(0);
    let written_version: Option<String> = row.get(1);
    let source_label: String = row.get(2);
    let current_updated_at: String = row.get(3);

    let expected_updated_at = written_version.ok_or_else(|| not_found(list_id))?;
    if expected_updated_at != current_updated_at {
        return Err(not_found(list_id));
    }

    Ok(Json(ReplacementSnapshotLatestResponse {
        snapshot_id,
        expected_updated_at,
        source_label,
    }))
}

/// OpenAPI document for this resource family.
#[derive(utoipa::OpenApi)]
#[openapi(
    info(title = "Reading List replacement snapshot", version = "1.0.0"),
    paths(get_latest_replacement_snapshot),
    components(schemas(ReplacementSnapshotLatestResponse)),
    modifiers(&ReplacementSnapshotSecurityAddon)
)]
pub(crate) struct ReadingListReplacementSnapshotApi;

struct ReplacementSnapshotSecurityAddon;

impl utoipa::Modify for ReplacementSnapshotSecurityAddon {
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
