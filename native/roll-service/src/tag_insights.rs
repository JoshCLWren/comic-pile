//! Reader-scoped metadata for one tag: where it is assigned, which comics it
//! effectively tags, and the rating spread over those comics.
//!
//! The comic list follows the same effective-tag paths as Roll and library search
//! (direct issue, owning thread, canonical reading-list membership), so the
//! reported count matches what the reader sees on a comic rather than only the
//! direct `Issue` assignments.

use crate::{
    auth::AuthenticatedUser,
    db,
    tags::{load_tag_conn, not_found, Tag},
    ApiError, AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use utoipa_axum::router::OpenApiRouter;

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 200;

/// Bounded keyset paging for the tagged-comic list (#7608).
#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TagInsightsQuery {
    /// Maximum comics to return (1-200, default 50).
    pub limit: Option<i64>,
    /// Opaque `next_cursor` from the previous page. Omit for the first page.
    pub cursor: Option<String>,
}

/// The sort key of the last comic on a page: series title, position, issue id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ComicCursor {
    t: String,
    p: i32,
    i: i32,
}

impl ComicCursor {
    fn encode(&self) -> String {
        #[allow(clippy::expect_used)]
        let bytes = serde_json::to_vec(self).expect("comic cursor is serializable");
        URL_SAFE_NO_PAD.encode(bytes)
    }

    fn decode(token: &str) -> Result<Self, ApiError> {
        URL_SAFE_NO_PAD
            .decode(token)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or_else(|| ApiError::BadRequest("cursor is not valid".to_string()))
    }
}

impl TagInsightsQuery {
    fn bounded(&self) -> Result<(i64, Option<ComicCursor>), ApiError> {
        let limit = self.limit.unwrap_or(DEFAULT_LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(ApiError::BadRequest(format!(
                "limit must be between 1 and {MAX_LIMIT}"
            )));
        }
        let cursor = match self.cursor.as_deref().filter(|token| !token.is_empty()) {
            Some(token) => Some(ComicCursor::decode(token)?),
            None => None,
        };
        Ok((limit, cursor))
    }
}

/// One comic the tag applies to, with the reader's saved rating when present.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TagInsightsComic {
    pub issue_id: i32,
    pub thread_id: i32,
    pub thread_title: String,
    pub issue_number: String,
    pub status: String,
    #[schema(required)]
    pub read_at: Option<String>,
    #[schema(required)]
    pub rating: Option<f64>,
    /// Assignment kinds that make the tag effective here, e.g. `Issue`,
    /// `Thread`, `ReadingList`.
    pub sources: Vec<String>,
}

/// Rating spread over the rated comics carrying the tag.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TagRatingStats {
    pub rated_comics: i64,
    #[schema(required)]
    pub average: Option<f64>,
    #[schema(required)]
    pub median: Option<f64>,
    #[schema(required)]
    pub minimum: Option<f64>,
    #[schema(required)]
    pub maximum: Option<f64>,
}

/// Everything the tag metadata view renders in one read.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TagInsightsResponse {
    pub tag: Tag,
    /// Direct assignments owned by the reader, by target type.
    pub assignments_by_target_type: BTreeMap<String, i64>,
    pub total_assignments: i64,
    /// Distinct comics where the tag is effective (direct or inherited).
    pub comic_count: i64,
    pub read_comics: i64,
    pub unread_comics: i64,
    pub ratings: TagRatingStats,
    pub comics: Vec<TagInsightsComic>,
    pub limit: i64,
    pub has_more: bool,
    /// Pass as `cursor` to read the next page; null on the last page.
    #[schema(required)]
    pub next_cursor: Option<String>,
}

/// The reader's comics carrying the tag, each with its assignment kinds, and
/// the latest saved rating as a per-comic lookup.
///
/// A tag can cover thousands of comics, and the planner badly underestimates
/// how many. Reading from the tag outward and touching each comic through an
/// index keeps the work proportional to the tag whichever plan is chosen:
/// nothing here joins one derived list to another.
const TAGGED_COMICS_CTES: &str = r#"
WITH sources AS (
    SELECT i.id AS issue_id,
           CASE WHEN ta.issue_id IS NOT NULL THEN 'Issue'
                WHEN ta.thread_id IS NOT NULL THEN 'Thread'
                ELSE 'ReadingList' END AS target_type
    FROM tag_assignments_arc ta
    JOIN issues i ON i.id = ta.issue_id
    JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
    WHERE ta.tag_id = $2 AND ta.issue_id IS NOT NULL
    UNION ALL
    SELECT i.id,
           CASE WHEN ta.issue_id IS NOT NULL THEN 'Issue'
                WHEN ta.thread_id IS NOT NULL THEN 'Thread'
                ELSE 'ReadingList' END AS target_type
    FROM tag_assignments_arc ta
    JOIN threads t ON t.id = ta.thread_id AND t.user_id = $1
    JOIN issues i ON i.thread_id = t.id
    WHERE ta.tag_id = $2 AND ta.thread_id IS NOT NULL
    UNION ALL
    SELECT i.id,
           CASE WHEN ta.issue_id IS NOT NULL THEN 'Issue'
                WHEN ta.thread_id IS NOT NULL THEN 'Thread'
                ELSE 'ReadingList' END AS target_type
    FROM tag_assignments_arc ta
    JOIN custom_cbl_lists l ON l.id = ta.custom_cbl_list_id AND l.user_id = $1
    JOIN custom_cbl_entries e ON e.list_id = l.id
    JOIN issues i ON i.id = e.issue_id
    JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
    WHERE ta.tag_id = $2 AND ta.custom_cbl_list_id IS NOT NULL
),
tagged AS (
    SELECT issue_id,
           array_agg(DISTINCT target_type::text ORDER BY target_type::text) AS sources
      FROM sources
     GROUP BY issue_id
)"#;

/// The latest saved rating of `i`.
///
/// Only the `(type, issue_id)` index may serve this. Both the aggregate (rather
/// than `ORDER BY ... LIMIT 1`) and the unindexable owner check keep the planner
/// from walking the reader's whole history once per comic.
const LATEST_RATING_JOIN: &str = r#"
  LEFT JOIN LATERAL (
      SELECT (array_agg(e.rating ORDER BY e.timestamp DESC, e.id DESC))[1] AS rating
        FROM events e
       WHERE e.type = 'rate'
         AND e.issue_id = i.id
         AND e.user_id IS NOT DISTINCT FROM $1
         AND e.rating IS NOT NULL
         AND e.undone_by_snapshot_id IS NULL
  ) lr ON TRUE"#;

/// Counts and rating spread over every tagged comic.
fn summary_sql() -> String {
    format!(
        "{TAGGED_COMICS_CTES}
SELECT COUNT(*)::bigint,
       COUNT(*) FILTER (WHERE i.status = 'read')::bigint,
       COUNT(*) FILTER (WHERE i.status <> 'read')::bigint,
       COUNT(lr.rating)::bigint,
       AVG(lr.rating),
       percentile_cont(0.5) WITHIN GROUP (ORDER BY lr.rating),
       MIN(lr.rating),
       MAX(lr.rating)
  FROM tagged tg
  JOIN LATERAL (SELECT id, status FROM issues WHERE id = tg.issue_id) i ON TRUE{LATEST_RATING_JOIN}"
    )
}

/// One page of tagged comics after the cursor's sort key; ratings are read for
/// that page only. `$3` is the page size plus one, so the extra row only says
/// whether another page exists.
fn page_sql() -> String {
    format!(
        "{TAGGED_COMICS_CTES},
page AS MATERIALIZED (
    SELECT i.id, i.thread_id, t.title AS thread_title, i.issue_number, i.status,
           to_char(i.read_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS read_at,
           i.position, tg.sources
      FROM tagged tg
      JOIN LATERAL (
          SELECT id, thread_id, issue_number, status, read_at, position
            FROM issues WHERE id = tg.issue_id
      ) i ON TRUE
      JOIN threads t ON t.id = i.thread_id
     WHERE $4::text IS NULL
        OR (t.title, i.position, i.id) > ($4::text, $5::integer, $6::integer)
     ORDER BY t.title, i.position, i.id
     LIMIT $3
)
SELECT i.id, i.thread_id, i.thread_title, i.issue_number, i.status,
       i.read_at, lr.rating, i.sources, i.position
  FROM page i{LATEST_RATING_JOIN}
 ORDER BY i.thread_title, i.position, i.id"
    )
}

/// Direct assignments of this tag whose target belongs to the reader.
///
/// Parameters follow the endpoint convention (`$1` reader, `$2` tag) so every
/// query in this read can share one worst-plan row-work regression.
const ASSIGNMENTS_SQL: &str = r#"
SELECT CASE WHEN ta.issue_id IS NOT NULL THEN 'Issue'
            WHEN ta.thread_id IS NOT NULL THEN 'Thread'
            ELSE 'ReadingList' END AS target_type,
       COUNT(*)::bigint
  FROM tag_assignments_arc ta
 WHERE ta.tag_id = $2
   AND CASE
         WHEN ta.issue_id IS NOT NULL THEN EXISTS (
             SELECT 1 FROM issues i JOIN threads t ON t.id = i.thread_id
              WHERE i.id = ta.issue_id AND t.user_id = $1)
         WHEN ta.thread_id IS NOT NULL THEN EXISTS (
             SELECT 1 FROM threads t WHERE t.id = ta.thread_id AND t.user_id = $1)
         WHEN ta.custom_cbl_list_id IS NOT NULL THEN EXISTS (
             SELECT 1 FROM custom_cbl_lists l
              WHERE l.id = ta.custom_cbl_list_id AND l.user_id = $1)
         ELSE FALSE
       END
 GROUP BY target_type"#;

/// Read one tag and aggregate the reader's tagged comics and rating spread.
#[utoipa::path(
    get,
    path = "/api/v2/tags/{tag_id}/insights",
    tag = "tags",
    operation_id = "get_tag_insights",
    params(
        ("tag_id" = i32, Path, description = "Tag id"),
        TagInsightsQuery
    ),
    responses(
        (status = 200, description = "Tag metadata, tagged comics and rating statistics", body = TagInsightsResponse),
        (status = 400, description = "Path id is not an integer (plain text), or paging is out of range (application/json)", content((crate::ErrorBody<'static> = "application/json"), (String = "text/plain"))),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Tag not found, or not visible to the reader", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_tag_insights(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(tag_id): Path<i32>,
    Query(query): Query<TagInsightsQuery>,
) -> Result<Json<TagInsightsResponse>, ApiError> {
    let (limit, cursor) = query.bounded()?;
    let user_id = user.id();
    let mut conn = db::checkout(&state).await?;
    let tag = match load_tag_conn(&conn, tag_id).await? {
        Some(tag) => tag,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    if tag.scope == "private" && tag.owner_user_id != Some(user_id) {
        return Err(not_found(&format!("Tag {tag_id} does not exist")));
    }

    // The summary/page statements are multi-CTE reads the planner prices
    // above their real cost, so a production-shaped tag can trigger JIT
    // compilation on every unnamed-statement request and blow the 10s
    // deadline (#8294), as ambientCovers did. `SET LOCAL` keeps jit=off
    // inside this read transaction, so it never reaches the pooled
    // connection.
    let transaction = conn.transaction().await.map_err(db::query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(db::query_error)?;
    let mut assignments_by_target_type = BTreeMap::new();
    for row in transaction
        .query(ASSIGNMENTS_SQL, &[&user_id, &tag_id])
        .await
        .map_err(db::query_error)?
    {
        assignments_by_target_type.insert(row.get::<_, String>(0), row.get::<_, i64>(1));
    }
    let total_assignments = assignments_by_target_type.values().sum();

    let summary = transaction
        .query_one(&summary_sql(), &[&user_id, &tag_id])
        .await
        .map_err(db::query_error)?;
    let comic_count: i64 = summary.get(0);
    let read_comics: i64 = summary.get(1);
    let unread_comics: i64 = summary.get(2);
    let ratings = TagRatingStats {
        rated_comics: summary.get(3),
        average: summary.get(4),
        median: summary.get(5),
        minimum: summary.get(6),
        maximum: summary.get(7),
    };

    let (after_title, after_position, after_id) = match &cursor {
        Some(cursor) => (Some(cursor.t.as_str()), Some(cursor.p), Some(cursor.i)),
        None => (None, None, None),
    };
    let fetch = limit + 1;
    let rows = transaction
        .query(
            &page_sql(),
            &[
                &user_id,
                &tag_id,
                &fetch,
                &after_title,
                &after_position,
                &after_id,
            ],
        )
        .await
        .map_err(db::query_error)?;
    let has_more = rows.len() as i64 > limit;
    let mut comics: Vec<TagInsightsComic> = rows
        .iter()
        .map(|row| TagInsightsComic {
            issue_id: row.get(0),
            thread_id: row.get(1),
            thread_title: row.get(2),
            issue_number: row.get(3),
            status: row.get(4),
            read_at: row.get(5),
            rating: row.get(6),
            sources: row.get(7),
        })
        .collect();
    comics.truncate(limit as usize);
    transaction.commit().await.map_err(db::query_error)?;
    // The cursor is the sort key of the last comic shown, never a count.
    let next_cursor = has_more
        .then(|| rows.get(comics.len().wrapping_sub(1)))
        .flatten()
        .map(|row| {
            ComicCursor {
                t: row.get(2),
                p: row.get(8),
                i: row.get(0),
            }
            .encode()
        });

    Ok(Json(TagInsightsResponse {
        tag,
        assignments_by_target_type,
        total_assignments,
        comic_count,
        read_comics,
        unread_comics,
        ratings,
        comics,
        limit,
        has_more,
        next_cursor,
    }))
}

/// Contract registration for the tag insights read.
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new().routes(utoipa_axum::routes!(get_tag_insights))
}

#[cfg(test)]
mod tests;
