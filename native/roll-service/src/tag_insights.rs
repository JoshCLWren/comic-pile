//! Reader-scoped metadata for one tag: where it is assigned, which comics it
//! effectively tags, and the rating spread over those comics.
//!
//! The comic list uses the same effective-tag paths as Roll and library search
//! (direct issue, owning thread, canonical reading-list membership), so the
//! reported count matches what the reader sees on a comic rather than only the
//! direct `Issue` assignments.

use crate::{
    auth::AuthenticatedUser,
    db,
    tags::{effective_sources::EFFECTIVE_TAG_SOURCES_CTE, load_tag_conn, not_found, Tag},
    ApiError, AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use utoipa_axum::router::OpenApiRouter;

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 200;

/// Bounded paging for the tagged-comic list.
#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TagInsightsQuery {
    /// Maximum comics to return (1-200, default 50).
    pub limit: Option<i64>,
    /// Comics to skip before the page (default 0).
    pub offset: Option<i64>,
}

impl TagInsightsQuery {
    fn bounded(&self) -> Result<(i64, i64), ApiError> {
        let limit = self.limit.unwrap_or(DEFAULT_LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(ApiError::BadRequest(format!(
                "limit must be between 1 and {MAX_LIMIT}"
            )));
        }
        let offset = self.offset.unwrap_or(0);
        if offset < 0 {
            return Err(ApiError::BadRequest(
                "offset must be zero or greater".to_string(),
            ));
        }
        Ok((limit, offset))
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
    pub offset: i64,
    pub has_more: bool,
}

/// Shared CTE prefix: the reader's comics, the effective tag paths, and the
/// latest saved rating per tagged comic.
fn base_sql() -> String {
    format!(
        r#"
WITH owned AS (
    SELECT i.id, i.thread_id
      FROM issues i
      JOIN threads t ON t.id = i.thread_id
     WHERE t.user_id = $1
),
{EFFECTIVE_TAG_SOURCES_CTE},
tagged AS (
    SELECT DISTINCT issue_id
      FROM effective_tag_sources
     WHERE tag_id = $2
),
latest_rating AS (
    SELECT DISTINCT ON (e.issue_id) e.issue_id, e.rating
      FROM events e
      JOIN tagged tg ON tg.issue_id = e.issue_id
     WHERE e.user_id = $1
       AND e.type = 'rate'
       AND e.rating IS NOT NULL
       AND e.context->>'undone_by_snapshot_id' IS NULL
     ORDER BY e.issue_id, e.timestamp DESC, e.id DESC
),
comics AS (
    SELECT i.id AS issue_id, i.thread_id, t.title AS thread_title,
           i.issue_number, i.status,
           to_char(i.read_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS read_at,
           lr.rating, i.position
      FROM tagged tg
      JOIN issues i ON i.id = tg.issue_id
      JOIN threads t ON t.id = i.thread_id
      LEFT JOIN latest_rating lr ON lr.issue_id = i.id
)"#
    )
}

/// Direct assignments of this tag whose target belongs to the reader.
const ASSIGNMENTS_SQL: &str = r#"
SELECT ta.target_type, COUNT(*)::bigint
  FROM tag_assignments ta
 WHERE ta.tag_id = $1
   AND CASE ta.target_type
         WHEN 'Issue' THEN EXISTS (
             SELECT 1 FROM issues i JOIN threads t ON t.id = i.thread_id
              WHERE i.id = ta.target_id AND t.user_id = $2)
         WHEN 'Thread' THEN EXISTS (
             SELECT 1 FROM threads t WHERE t.id = ta.target_id AND t.user_id = $2)
         WHEN 'ReadingList' THEN EXISTS (
             SELECT 1 FROM custom_cbl_lists l
              WHERE l.id = ta.target_id AND l.user_id = $2)
         ELSE FALSE
       END
 GROUP BY ta.target_type"#;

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
    let (limit, offset) = query.bounded()?;
    let user_id = user.id();
    let conn = db::checkout(&state).await?;
    let tag = match load_tag_conn(&conn, tag_id).await? {
        Some(tag) => tag,
        None => return Err(not_found(&format!("Tag {tag_id} does not exist"))),
    };
    if tag.scope == "private" && tag.owner_user_id != Some(user_id) {
        return Err(not_found(&format!("Tag {tag_id} does not exist")));
    }

    let mut assignments_by_target_type = BTreeMap::new();
    for row in conn
        .query(ASSIGNMENTS_SQL, &[&tag_id, &user_id])
        .await
        .map_err(db::query_error)?
    {
        assignments_by_target_type.insert(row.get::<_, String>(0), row.get::<_, i64>(1));
    }
    let total_assignments = assignments_by_target_type.values().sum();

    let base = base_sql();
    let summary = conn
        .query_one(
            &format!(
                "{base}
SELECT COUNT(*)::bigint,
       COUNT(*) FILTER (WHERE status = 'read')::bigint,
       COUNT(*) FILTER (WHERE status <> 'read')::bigint,
       COUNT(rating)::bigint,
       AVG(rating),
       percentile_cont(0.5) WITHIN GROUP (ORDER BY rating),
       MIN(rating),
       MAX(rating)
  FROM comics"
            ),
            &[&user_id, &tag_id],
        )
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

    let rows = conn
        .query(
            &format!(
                "{base},
source_kinds AS (
    SELECT issue_id,
           array_agg(DISTINCT target_type ORDER BY target_type) AS sources
      FROM effective_tag_sources
     WHERE tag_id = $2
     GROUP BY issue_id
)
SELECT c.issue_id, c.thread_id, c.thread_title, c.issue_number, c.status,
       c.read_at, c.rating, COALESCE(sk.sources, ARRAY[]::text[])
  FROM comics c
  LEFT JOIN source_kinds sk ON sk.issue_id = c.issue_id
 ORDER BY c.thread_title, c.position, c.issue_id
 LIMIT $3 OFFSET $4"
            ),
            &[&user_id, &tag_id, &limit, &offset],
        )
        .await
        .map_err(db::query_error)?;
    let comics: Vec<TagInsightsComic> = rows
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
    let has_more = offset.saturating_add(comics.len() as i64) < comic_count;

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
        offset,
        has_more,
    }))
}

/// Contract registration for the tag insights read.
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new().routes(utoipa_axum::routes!(get_tag_insights))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> serde_json::Value {
        serde_json::to_value(contract_routes().into_openapi()).expect("tag insights OpenAPI")
    }

    #[test]
    fn insights_operation_is_documented_with_its_bounded_query() {
        let document = document();
        let operation = &document["paths"]["/api/v2/tags/{tag_id}/insights"]["get"];
        assert_eq!(operation["operationId"], "get_tag_insights");
        assert_eq!(operation["tags"], serde_json::json!(["tags"]));
        let parameters = operation["parameters"].to_string();
        assert!(parameters.contains("\"name\":\"limit\""), "{parameters}");
        assert!(parameters.contains("\"name\":\"offset\""), "{parameters}");
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/TagInsightsResponse"
        );
    }

    #[test]
    fn paging_is_bounded() {
        assert_eq!(TagInsightsQuery::default().bounded().unwrap(), (50, 0));
        assert_eq!(
            TagInsightsQuery {
                limit: Some(200),
                offset: Some(7)
            }
            .bounded()
            .unwrap(),
            (200, 7)
        );
        for query in [
            TagInsightsQuery {
                limit: Some(0),
                offset: None,
            },
            TagInsightsQuery {
                limit: Some(201),
                offset: None,
            },
            TagInsightsQuery {
                limit: None,
                offset: Some(-1),
            },
        ] {
            assert!(query.bounded().is_err(), "{query:?}");
        }
    }
}
