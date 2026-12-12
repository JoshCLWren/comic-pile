//! Owner-scoped Reading List collection summaries.
//!
//! The saved-list index needs exact progress and a bounded cover preview per
//! list. It must never load Option inputs or the eligibility graph that the full
//! reader owns, so this projection is deliberately separate from `reading_list`
//! (#6721).

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{extract::State, Json};
use serde::Serialize;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingListSummary {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub mode: String,
    pub issue_count: i32,
    pub updated_at: String,
    /// Entries shown in progress: everything except issues skipped in this list.
    pub active_count: i32,
    /// Active entries whose canonical issue status is read.
    pub read_count: i32,
    /// Up to five authored entry issue ids in saved order. The index gallery
    /// renders at most five covers, so the collection read never projects a
    /// whole list (or its eligibility graph) to draw a tile.
    pub preview_issue_ids: Vec<i32>,
}

/// Documentation-only operation for the Reading List collection.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists",
    tag = "reading-lists",
    description = "Owner-scoped compact Reading List rows ordered by name.",
    responses(
        (status = 200, description = "Owned Reading Lists", body = Vec<ReadingListSummary>),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_reading_lists_documentation() {}

/// `GET /api/v2/reading-lists`
pub async fn list_reading_lists(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<Vec<ReadingListSummary>>, ApiError> {
    let conn = db::checkout(&state).await?;
    // One owner-scoped set-based read serves the whole index: exact progress
    // counts and the first five authored issue ids per list. It deliberately
    // does not load Option inputs or the eligibility graph; the full reader is
    // only for an explicitly opened list.
    let rows = conn
        .query(
            "WITH owned AS (
                 SELECT id FROM custom_cbl_lists WHERE user_id=$1
             ),
             counts AS (
                 SELECT e.list_id,
                        count(*)::int AS issue_count,
                        count(*) FILTER (WHERE NOT e.skipped)::int AS active_count,
                        count(*) FILTER (WHERE NOT e.skipped AND i.status='read')::int
                            AS read_count
                 FROM custom_cbl_entries e
                 LEFT JOIN issues i ON i.id=e.issue_id
                 WHERE e.list_id IN (SELECT id FROM owned)
                 GROUP BY e.list_id
             ),
             ranked AS (
                 SELECT e.list_id, e.issue_id,
                        row_number() OVER (
                            PARTITION BY e.list_id ORDER BY e.position, e.id
                        ) AS rn
                 FROM custom_cbl_entries e
                 WHERE e.list_id IN (SELECT id FROM owned)
             ),
             previews AS (
                 SELECT list_id, array_agg(issue_id ORDER BY rn)::int[] AS preview_issue_ids
                 FROM ranked
                 WHERE rn <= 5
                 GROUP BY list_id
             )
             SELECT l.id, l.name, l.description, l.mode, l.updated_at::text,
                    COALESCE(c.issue_count, 0),
                    COALESCE(c.active_count, 0),
                    COALESCE(c.read_count, 0),
                    COALESCE(p.preview_issue_ids, ARRAY[]::int[])
             FROM custom_cbl_lists l
             LEFT JOIN counts c ON c.list_id=l.id
             LEFT JOIN previews p ON p.list_id=l.id
             WHERE l.user_id=$1
             ORDER BY lower(l.name), l.id",
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    Ok(Json(
        rows.iter()
            .map(|row| ReadingListSummary {
                id: row.get(0),
                name: row.get(1),
                description: row.get(2),
                mode: row.get(3),
                updated_at: row.get(4),
                issue_count: row.get(5),
                active_count: row.get(6),
                read_count: row.get(7),
                preview_issue_ids: row.get(8),
            })
            .collect(),
    ))
}
