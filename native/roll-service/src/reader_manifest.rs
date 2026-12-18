//! Owner-scoped bulk reading manifest read.
//!
//! `GET /api/v2/readerManifest` returns the authenticated reader's complete
//! thread/issue snapshot in one response so local clients do not need one
//! request per thread. The query is owner-scoped, includes active, completed
//! and excluded threads, excludes merged issues, and orders threads by id and
//! issues by `(position, id)`. Responses are compact JSON and are covered by
//! the authenticated HTTP cache policy with a weak ETag for conditional GETs.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{extract::State, Json};
use serde::Serialize;
use std::sync::Arc;
use utoipa_axum::router::OpenApiRouter;

/// Authenticated owner identity included in the manifest.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReaderManifestUser {
    pub id: i32,
    pub username: String,
}

/// One owner-scoped issue row in reading order.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReaderManifestIssue {
    pub id: i32,
    pub thread_id: i32,
    pub issue_number: String,
    pub position: i32,
    pub status: String,
}

/// One owner-scoped thread with all of its visible issues.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReaderManifestThread {
    pub id: i32,
    pub title: String,
    #[schema(required)]
    pub format: Option<String>,
    pub status: String,
    pub issues: Vec<ReaderManifestIssue>,
}

/// Complete reader manifest response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReaderManifestResponse {
    pub user: ReaderManifestUser,
    pub threads: Vec<ReaderManifestThread>,
}

/// One set-based owner-scoped read for user identity, threads and issues.
/// The left joins keep an empty thread and a reader with no threads visible;
/// merged issues are excluded, and deterministic ordering makes the response
/// (and its ETag) stable across requests.
const READER_MANIFEST_SQL: &str = r#"
SELECT u.username,
       t.id, t.title, t.format, t.status,
       i.id, i.thread_id, i.issue_number, i.position, i.status
FROM users u
LEFT JOIN threads t ON t.user_id = u.id
LEFT JOIN issues i ON i.thread_id = t.id AND i.merged_into_issue_id IS NULL
WHERE u.id = $1
ORDER BY t.id ASC NULLS LAST, i.position ASC NULLS LAST, i.id ASC NULLS LAST
"#;

/// `GET /api/v2/readerManifest` — complete owner-scoped reader snapshot.
#[utoipa::path(
    get,
    path = "/api/v2/readerManifest",
    tag = "readerManifest",
    operation_id = "get_reader_manifest",
    description = "Return one authenticated reader's complete thread and issue manifest (active, completed, excluded) in one owner-scoped read, with existing private ETag revalidation.",
    responses(
        (status = 200, description = "Complete owner-scoped reader manifest", body = ReaderManifestResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_reader_manifest(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<ReaderManifestResponse>, ApiError> {
    let connection = db::checkout(&state).await?;
    let rows = connection
        .query(READER_MANIFEST_SQL, &[&user.id()])
        .await
        .map_err(db::query_error)?;
    let first = rows
        .first()
        .ok_or_else(|| ApiError::Unauthorized("Not authenticated".to_string()))?;
    let username: String = first.try_get(0).map_err(db::query_error)?;
    let mut threads: Vec<ReaderManifestThread> = Vec::new();
    for row in &rows {
        let thread_id: Option<i32> = row.try_get(1).map_err(db::query_error)?;
        let Some(thread_id) = thread_id else {
            continue;
        };
        if threads.last().map(|thread| thread.id) != Some(thread_id) {
            threads.push(ReaderManifestThread {
                id: thread_id,
                title: row.try_get(2).map_err(db::query_error)?,
                format: row.try_get(3).map_err(db::query_error)?,
                status: row.try_get(4).map_err(db::query_error)?,
                issues: Vec::new(),
            });
        }
        let issue_id: Option<i32> = row.try_get(5).map_err(db::query_error)?;
        if let Some(issue_id) = issue_id {
            let issue_thread_id: i32 = row.try_get(6).map_err(db::query_error)?;
            let issue_number: String = row.try_get(7).map_err(db::query_error)?;
            let position: i32 = row.try_get(8).map_err(db::query_error)?;
            let status: String = row.try_get(9).map_err(db::query_error)?;
            if let Some(thread) = threads.last_mut() {
                thread.issues.push(ReaderManifestIssue {
                    id: issue_id,
                    thread_id: issue_thread_id,
                    issue_number,
                    position,
                    status,
                });
            }
        }
    }
    Ok(Json(ReaderManifestResponse {
        user: ReaderManifestUser {
            id: user.id(),
            username,
        },
        threads,
    }))
}

/// The runtime mount and canonical contract share one registration.
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new().routes(utoipa_axum::routes!(get_reader_manifest))
}
