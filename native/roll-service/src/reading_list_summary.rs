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

/// The committed decision document rebuilt from the typed tables (#7650).
///
/// `selections_json` is retired (#7661) and no longer read or written; this
/// query uses only the typed rows. `sl.id` is the source-link alias every caller joins. A
/// link with no saved decisions projects an empty document, exactly like the
/// writer's all-empty object; no link projects SQL NULL. The overlap answers
/// keep their committed order. The two included fragments are shared with the
/// adoption and commit paths.
pub(crate) const LIST_METADATA_SQL: &str = concat!(
    "SELECT l.id, l.name, l.description, l.mode, l.created_at::text, l.updated_at::text,
                    count(e.id)::int,
                    COALESCE(sl.list_version, 0), sl.source_revision_sha, sl.source_content_hash,",
    include_str!("source_link_selections_text.sql"),
    ",",
    include_str!("source_link_overlap_text.sql"),
    ",",
    include_str!("reading_list_catalog_name.sql"),
    "
             FROM custom_cbl_lists l
             LEFT JOIN custom_cbl_entries e ON e.list_id=l.id
             LEFT JOIN custom_cbl_source_links sl
                    ON sl.custom_cbl_list_id=l.id AND sl.user_id=l.user_id
             WHERE l.id=$1 AND l.user_id=$2
             GROUP BY l.id, sl.id, sl.list_version, sl.source_revision_sha, sl.source_content_hash"
);

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadingListSummary {
    pub id: i32,
    pub name: String,
    pub catalog_name: Option<String>,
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

/// List the caller's Reading Lists.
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
pub async fn list_reading_lists(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<Vec<ReadingListSummary>>, ApiError> {
    let conn = db::checkout(&state).await?;
    // One owner-scoped set-based read serves the whole index: exact progress
    // counts and the first five authored issue ids per list. It deliberately
    // does not load Option inputs or the eligibility graph; the full reader is
    // only for an explicitly opened list. A committed whole-list stop hides
    // the list from Following and search, not from its direct detail or Undo.
    // A branch stop or manually skipped entries are not an End marker.
    let rows = conn
        .query(
            concat!(
                "WITH visible_lists AS (
                 SELECT l.id FROM custom_cbl_lists l
                 WHERE l.user_id=$1 AND NOT EXISTS (
                     SELECT 1 FROM reading_abandonment_operations op
                     WHERE op.user_id=l.user_id AND op.list_id=l.id
                       AND op.mode='whole_list' AND op.status='committed'
                 )
             ), ranked AS (
                 SELECT e.list_id, e.issue_id, e.skipped, i.status,
                        row_number() OVER (
                            PARTITION BY e.list_id ORDER BY e.position, e.id
                        ) AS authored_rank
                 FROM custom_cbl_entries e
                 JOIN visible_lists l ON l.id=e.list_id
                 LEFT JOIN issues i ON i.id=e.issue_id
             )
             SELECT l.id, l.name, l.description, l.mode, l.updated_at::text,
                    count(r.issue_id)::int,
                    count(*) FILTER (WHERE NOT r.skipped)::int,
                    count(*) FILTER (WHERE NOT r.skipped AND r.status='read')::int,
                    COALESCE(
                        array_agg(r.issue_id ORDER BY r.authored_rank)
                            FILTER (WHERE r.authored_rank <= 5),
                        '{}'::int[]
                    ), ",
                include_str!("reading_list_catalog_name.sql"),
                "
             FROM custom_cbl_lists l
             JOIN visible_lists v ON v.id=l.id
             LEFT JOIN ranked r ON r.list_id=l.id
             GROUP BY l.id
             ORDER BY lower(l.name), l.id"
            ),
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    Ok(Json(
        rows.iter()
            .map(|row| ReadingListSummary {
                id: row.get(0),
                name: row.get(1),
                catalog_name: row.get(9),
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
