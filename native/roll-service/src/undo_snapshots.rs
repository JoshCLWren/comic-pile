//! Native same-path undo snapshots read (#4839, parent #4335).
//!
//! Migrates `GET /api/undo/{session_id}/snapshots` and
//! `GET /api/v1/undo/{session_id}/snapshots` to the native Rust router with
//! identical method/path and wire contract.
//!
//! Wire parity with Python `list_session_snapshots` (`app/api/undo.py`):
//!
//! * Ownership: session must belong to the authenticated user (404 if not found or foreign).
//! * Returns snapshots in reverse chronological order (newest first).
//! * Timestamps emitted as UTC `...Z` strings.
//!
//! Bounded read: one owner-scoped aggregated snapshots query. Ownership is
//! part of the same statement that projects the rows, so a foreign or missing
//! session is indistinguishable and no second lookup can race it.

#![forbid(unsafe_code)]

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::ToSchema;

/// Snapshot item in the list response.
#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
pub struct UndoSnapshotItem {
    pub id: i32,
    pub session_id: i32,
    pub created_at: String,
    pub description: Option<String>,
    pub event_id: Option<i32>,
}

/// Undo snapshots list response.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct UndoSnapshotsResponse {
    pub session_id: i32,
    pub snapshots: Vec<UndoSnapshotItem>,
}

/// One bounded statement: verify session ownership and project its snapshots
/// without a second, unscoped lookup. The `[]` fallback preserves the Python
/// wire contract for an owned session with no restore points.
///
/// #3230: only live per-action undo evidence is listed. Rows are keyed by
/// owner (and, for ratings, by event); expired evidence and retired
/// session-start/full snapshots (already expired by V25) stay stored but are
/// never offered as restore points. `session_id` in each item falls back to
/// the path session for rows written after writers stopped stamping it.
const OWNED_SNAPSHOTS_SQL: &str = "SELECT COALESCE((
     SELECT json_agg(json_build_object(
         'id', s.id,
         'session_id', COALESCE(s.session_id, rs.id),
         'created_at', to_char(s.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
         'description', s.description,
         'event_id', s.event_id
     ) ORDER BY s.created_at DESC, s.id DESC)
     FROM snapshots s
     WHERE s.user_id = rs.user_id
       AND (s.expires_at IS NULL OR s.expires_at > NOW())
       AND (s.thread_states ->> '_version') = '2'
 ), '[]'::json)::text
 FROM sessions rs
 WHERE rs.id = $1 AND rs.user_id = $2";

fn not_found() -> ApiError {
    ApiError::with_status(StatusCode::NOT_FOUND, "Session not found".to_string())
}

fn internal() -> ApiError {
    ApiError::with_status(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Internal Server Error".to_string(),
    )
}

/// `GET /api/undo/{session_id}/snapshots` and `GET /api/v1/undo/{session_id}/snapshots`.
pub async fn list_undo_snapshots(
    Path(session_id): Path<i32>,
    user: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<UndoSnapshotsResponse>, ApiError> {
    let connection = db::checkout(&state).await?;
    let row = db::query_one_optional(
        &state,
        connection,
        OWNED_SNAPSHOTS_SQL,
        &[&session_id, &user.id()],
    )
    .await?
    .ok_or_else(not_found)?;
    let snapshots: Vec<UndoSnapshotItem> = serde_json::from_str(row.get(0)).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        internal()
    })?;

    Ok(Json(UndoSnapshotsResponse {
        session_id,
        snapshots,
    }))
}

/// Documentation-only operation for the undo snapshots list.
#[utoipa::path(
    get,
    path = "/api/v2/undo/{session_id}/snapshots",
    tag = "undo",
    params(("session_id" = i32, Path, description = "Owned reading session")),
    responses(
        (status = 200, description = "Session restore snapshots", body = UndoSnapshotsResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Session not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_undo_snapshots_documentation() {}

/// OpenAPI document for the undo snapshots surface.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_undo_snapshots_documentation),
    components(schemas(
        UndoSnapshotItem,
        UndoSnapshotsResponse
    )),
    modifiers(&UndoSnapshotsSecurityAddon)
)]
pub struct UndoSnapshotsApi;

struct UndoSnapshotsSecurityAddon;

impl utoipa::Modify for UndoSnapshotsSecurityAddon {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, test_support};
    use utoipa::OpenApi;

    #[test]
    fn undo_snapshots_openapi_covers_v2_path() {
        let document = serde_json::to_value(UndoSnapshotsApi::openapi()).expect("openapi");
        let paths = document["paths"].as_object().expect("paths");
        let path = "/api/v2/undo/{session_id}/snapshots";
        assert!(paths.contains_key(path));
        assert!(!paths.contains_key("/api/undo/{session_id}/snapshots"));
        assert!(!paths.contains_key("/api/v1/undo/{session_id}/snapshots"));
        let operation = &document["paths"][path]["get"];
        assert!(operation["operationId"].is_string());
        assert!(operation["responses"]["200"].as_object().is_some());
        assert!(operation["responses"]["404"].as_object().is_some());
        assert!(operation["security"].is_array());
        assert!(document["components"]["schemas"]["UndoSnapshotsResponse"].is_object());
        assert!(document["components"]["schemas"]["UndoSnapshotItem"].is_object());
    }

    async fn database_fixture() -> (
        Arc<AppState>,
        AuthenticatedUser,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9101, 'undo-snapshots-test'), (9102, 'undo-snapshots-other');
                 INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, manual_die) VALUES (9301, 9101, NOW(), NULL, 6, NULL), (9302, 9102, NOW(), NULL, 6, NULL);
                 INSERT INTO snapshots (session_id, user_id, created_at, expires_at, description, event_id, thread_states) VALUES (9301, 9101, NOW(), NOW(), 'Session start', NULL, '{}'::json), (NULL, 9101, NOW() + interval '1 minute', NOW() + interval '90 days', 'Before rating', NULL, '{\"_version\": 2}'::json), (NULL, 9101, NOW() - interval '91 days', NOW() - interval '1 day', 'Expired rating', NULL, '{\"_version\": 2}'::json), (9302, 9102, NOW(), NOW() + interval '90 days', 'Other session', NULL, '{\"_version\": 2}'::json);",
            )
            .await
            .expect("seed undo snapshots fixture");
        drop(connection);
        (state, AuthenticatedUser::for_test(9101), guard)
    }

    #[tokio::test]
    async fn list_undo_snapshots_returns_owned_snapshots_to_disposable_postgres() {
        let (state, user, _guard) = database_fixture().await;
        let Json(response) = list_undo_snapshots(Path(9301), user, State(state.clone()))
            .await
            .expect("list snapshots");
        assert_eq!(response.session_id, 9301);
        // #3230: only live per-action delta evidence is a restore point. The
        // retired session-start row and the expired delta stay stored but are
        // not listed, and another user's delta never appears.
        assert_eq!(response.snapshots.len(), 1);
        assert_eq!(
            response.snapshots[0].description,
            Some("Before rating".to_string())
        );
        assert_eq!(response.snapshots[0].session_id, 9301);
    }

    #[tokio::test]
    async fn list_undo_snapshots_emits_empty_array_for_owned_session_without_snapshots() {
        let (state, _user, _guard) = database_fixture().await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username) VALUES (9103, 'undo-snapshots-empty');
                 INSERT INTO sessions (id, user_id, started_at, ended_at, start_die, manual_die)
                 VALUES (9303, 9103, NOW(), NULL, 6, NULL)",
            )
            .await
            .expect("seed owned session without snapshots");
        drop(connection);

        let Json(response) = list_undo_snapshots(
            Path(9303),
            AuthenticatedUser::for_test(9103),
            State(state.clone()),
        )
        .await
        .expect("list snapshots");
        assert_eq!(response.session_id, 9303);
        assert!(
            response.snapshots.is_empty(),
            "Python emits [] for an owned session with no restore points"
        );
    }

    #[tokio::test]
    async fn list_undo_snapshots_rejects_foreign_session() {
        let (state, user, _guard) = database_fixture().await;
        let missing = list_undo_snapshots(Path(9999), user, State(state.clone()))
            .await
            .expect_err("missing must 404");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(missing.detail(), "Session not found");

        let foreign = list_undo_snapshots(Path(9302), user, State(state.clone()))
            .await
            .expect_err("foreign must 404");
        assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
        assert_eq!(foreign.detail(), "Session not found");
    }
}
