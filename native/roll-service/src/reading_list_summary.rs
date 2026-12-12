//! Bounded, owner-scoped Reading List gallery summary projection (#6721).
//!
//! The index needs exact progress and the first five authored covers for every
//! owned list, but it must never open each list's full reader. One set-based
//! query supplies both, so the response stays small no matter how many entries
//! a list contains. The full reader remains exclusive to an opened list.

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
    /// Every authored entry, including skipped ones.
    pub issue_count: i32,
    /// Non-skipped entries, the denominator of gallery progress.
    pub active_issue_count: i32,
    /// Non-skipped entries whose canonical issue status is `read`.
    pub read_issue_count: i32,
    /// First five authored entry issue ids, in authored order, for the bounded
    /// gallery cover strip. Skipped entries keep their authored position.
    pub cover_issue_ids: Vec<i32>,
    pub updated_at: String,
}

/// `GET /api/v2/reading-lists`
///
/// The gallery projection is set-based: one bounded authored-order window per
/// list supplies the five cover ids, while aggregate counts supply exact
/// skipped/read progress.
pub async fn list_reading_lists(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<Vec<ReadingListSummary>>, ApiError> {
    let conn = db::checkout(&state).await?;
    let rows = conn
        .query(
            "WITH ranked AS (
                 SELECT e.list_id, e.issue_id, e.skipped, i.status,
                        row_number() OVER (
                            PARTITION BY e.list_id ORDER BY e.position, e.id
                        ) AS authored_rank
                 FROM custom_cbl_entries e
                 JOIN custom_cbl_lists l ON l.id=e.list_id
                 JOIN issues i ON i.id=e.issue_id
                 WHERE l.user_id=$1
             )
             SELECT l.id, l.name, l.description, l.mode, l.updated_at::text,
                    count(r.issue_id)::int,
                    count(*) FILTER (WHERE NOT r.skipped)::int,
                    count(*) FILTER (WHERE NOT r.skipped AND r.status='read')::int,
                    COALESCE(
                        array_agg(r.issue_id ORDER BY r.authored_rank)
                            FILTER (WHERE r.authored_rank <= 5),
                        '{}'::int[]
                    )
             FROM custom_cbl_lists l
             LEFT JOIN ranked r ON r.list_id=l.id
             WHERE l.user_id=$1
             GROUP BY l.id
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
                issue_count: row.get(5),
                active_issue_count: row.get(6),
                read_issue_count: row.get(7),
                cover_issue_ids: row.get(8),
                updated_at: row.get(4),
            })
            .collect(),
    ))
}
