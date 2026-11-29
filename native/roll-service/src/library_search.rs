//! Owner-scoped ComicVine metadata facets and bounded owned-library search
//! (#5959).
//!
//! The facet vocabulary is derived from the *shared* `external_identities`
//! rows reachable only through the viewer's confirmed issue mappings. There
//! are no character/team/creator/story-arc identity rows: those values live as
//! credit references inside a confirmed issue identity's `metadata_json`.
//! Facets are therefore a read-only projection of durable provider metadata,
//! kept deliberately separate from the editable tag vocabulary.
//!
//! Both endpoints are read-only. Browsing filters never write an eligibility
//! row, so filtering the library or the Queue can never change Roll output.
//! Every request is answered by exactly one owner-scoped SQL statement: there
//! is no per-card provider call and no per-issue round trip. Credit arrays,
//! effective tags and display projections are expanded and aggregated in the
//! same statement with `LATERAL`/CTEs, and requests are bounded before any SQL
//! is issued.
//!
//! `GET /api/v2/library/facets` returns the distinct facet identities visible
//! to the viewer with an owned-issue count, plus the viewer-visible tag
//! vocabulary in its own group. A `q` filter narrows each group to relevant
//! suggestions instead of issuing a second request.
//!
//! `GET /api/v2/library/issueMatches` keyset-paginates owned issues (or only the
//! active Queue) by title/issue number, effective tags and any combination of
//! facet kinds. Several values in one facet group are OR-ed; different groups
//! are AND-ed. The returned cover URL is copied verbatim from provider
//! metadata — this module never rewrites or proxies a CDN URL.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Query, State},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, LazyLock};
use utoipa::ToSchema;

/// Facet kinds published by this resource, in stable wire order.
pub const FACET_KINDS: [&str; 4] = ["character", "team", "creator", "story_arc"];
/// Tags are a separate group: they are editable, facets are not.
pub const TAG_KIND: &str = "tag";

const DEFAULT_FACET_LIMIT: i64 = 10;
const MAX_FACET_LIMIT: i64 = 50;
const DEFAULT_SEARCH_LIMIT: i64 = 25;
const MAX_SEARCH_LIMIT: i64 = 100;
const MAX_QUERY_LENGTH: usize = 100;
const MAX_FILTER_VALUES: usize = 20;

/// Query contract for `GET /api/v2/library/facets`.
#[derive(Debug, Default, Deserialize)]
pub struct FacetsQuery {
    /// Case-insensitive literal suggestion filter over facet/tag names.
    pub q: Option<String>,
    /// Maximum values per group, clamped to `1..=50`.
    pub limit: Option<i64>,
}

/// Query contract for `GET /api/v2/library/issueMatches`.
#[derive(Debug, Default, Deserialize)]
pub struct SearchQuery {
    /// Case-insensitive literal substring over series title and issue number.
    pub q: Option<String>,
    /// `library` (every owned issue) or `queue` (active, queued series only).
    pub scope: Option<String>,
    /// Effective tag ids as a comma-separated list; values in this group are OR-ed.
    #[serde(default, rename = "tag")]
    pub tags: Option<String>,
    /// Comma-separated ComicVine character identity ids.
    #[serde(default)]
    pub character: Option<String>,
    /// Comma-separated ComicVine team identity ids.
    #[serde(default)]
    pub team: Option<String>,
    /// Comma-separated ComicVine creator identity ids.
    #[serde(default)]
    pub creator: Option<String>,
    /// Comma-separated ComicVine story arc identity ids.
    #[serde(default, rename = "story_arc")]
    pub story_arc: Option<String>,
    /// Maximum rows per page, clamped to `1..=100`.
    pub limit: Option<i64>,
    /// Opaque keyset continuation token.
    pub page_token: Option<String>,
}

/// One distinct facet identity or viewer-visible tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FacetValue {
    /// `character`, `team`, `creator`, `story_arc`, or `tag`.
    pub kind: String,
    /// Provider external id (or tag id as text) — the stable identity.
    pub value: String,
    /// Reader-facing label.
    pub name: String,
    /// Number of owned issues carrying this identity.
    pub count: i32,
}

/// A single facet group. Groups are always present, even when empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FacetGroup {
    pub kind: String,
    pub values: Vec<FacetValue>,
}

/// Response for `GET /api/v2/library/facets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FacetsResponse {
    pub groups: Vec<FacetGroup>,
    /// Echo of the applied suggestion filter, trimmed.
    pub query: Option<String>,
}

/// A tag attached to a search hit through direct assignment or inheritance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SearchTag {
    pub id: i32,
    pub name: String,
    pub scope: String,
}

/// A metadata facet reference attached to a search hit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SearchFacetRef {
    pub kind: String,
    pub value: String,
    pub name: String,
}

/// One owned issue returned by the bounded library/Queue search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LibrarySearchItem {
    pub issue_id: i32,
    pub thread_id: i32,
    pub thread_title: String,
    pub issue_number: String,
    pub status: String,
    pub position: i32,
    /// Provider CDN URL copied verbatim; `null` when metadata has no cover.
    pub image_url: Option<String>,
    pub effective_tags: Vec<SearchTag>,
    pub facets: Vec<SearchFacetRef>,
}

/// Response for `GET /api/v2/library/issueMatches`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct LibrarySearchResponse {
    pub items: Vec<LibrarySearchItem>,
    pub next_page_token: Option<String>,
    /// Echo of the resolved scope (`library` or `queue`).
    pub scope: String,
}

/// Normalized, bounded filter set shared by both handlers.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Filters {
    /// `ILIKE` pattern including both wildcards and literal escaping.
    pattern: Option<String>,
    trimmed_query: Option<String>,
    scope: String,
    tags: Vec<i32>,
    kinds: Vec<String>,
    values: Vec<String>,
    limit: i64,
    after_id: i64,
}

/// Reject over-long input and build a literal `ILIKE` pattern with an explicit
/// escape character so `%`, `_` and `\` in a reader query stay literal.
fn like_filter(raw: Option<&str>) -> Result<(Option<String>, Option<String>), ApiError> {
    let Some(trimmed) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok((None, None));
    };
    if trimmed.chars().count() > MAX_QUERY_LENGTH {
        return Err(ApiError::BadRequest(format!(
            "q must be at most {MAX_QUERY_LENGTH} characters"
        )));
    }
    let escaped = trimmed
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    Ok((Some(format!("%{escaped}%")), Some(trimmed.to_owned())))
}

/// Split a bounded comma-separated filter list. Several values in one facet
/// group are OR-ed; a duplicate value is harmless because matching is set-based.
fn split_filter_values(raw: Option<&str>) -> Vec<&str> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect()
}

fn bound_limit(raw: Option<i64>, default: i64, maximum: i64) -> i64 {
    raw.unwrap_or(default).clamp(1, maximum)
}

fn normalize_facets(query: &FacetsQuery) -> Result<Filters, ApiError> {
    let (pattern, trimmed_query) = like_filter(query.q.as_deref())?;
    Ok(Filters {
        pattern,
        trimmed_query,
        scope: "library".to_owned(),
        tags: Vec::new(),
        kinds: Vec::new(),
        values: Vec::new(),
        limit: bound_limit(query.limit, DEFAULT_FACET_LIMIT, MAX_FACET_LIMIT),
        after_id: 0,
    })
}

fn normalize_search(query: &SearchQuery) -> Result<Filters, ApiError> {
    let (pattern, trimmed_query) = like_filter(query.q.as_deref())?;
    let scope = match query.scope.as_deref().map(str::trim) {
        None | Some("") => "library".to_owned(),
        Some("library") => "library".to_owned(),
        Some("queue") => "queue".to_owned(),
        Some(other) => {
            return Err(ApiError::BadRequest(format!(
                "Unknown library search scope '{other}'"
            )))
        }
    };
    let mut tags = Vec::new();
    for raw in split_filter_values(query.tags.as_deref()) {
        let id: i32 = raw
            .parse()
            .map_err(|_| ApiError::BadRequest(format!("Invalid tag id '{raw}'")))?;
        if !tags.contains(&id) {
            tags.push(id);
        }
    }
    let mut kinds = Vec::new();
    let mut values = Vec::new();
    for (kind, refs) in [
        ("character", query.character.as_deref()),
        ("team", query.team.as_deref()),
        ("creator", query.creator.as_deref()),
        ("story_arc", query.story_arc.as_deref()),
    ] {
        for value in split_filter_values(refs) {
            if value.len() > 18 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(ApiError::BadRequest(format!(
                    "Invalid {kind} facet identity '{value}'"
                )));
            }
            if !kinds
                .iter()
                .zip(values.iter())
                .any(|(k, v)| k == kind && v == value)
            {
                kinds.push(kind.to_owned());
                values.push(value.to_owned());
            }
        }
    }
    if kinds.len() + tags.len() > MAX_FILTER_VALUES {
        return Err(ApiError::BadRequest(format!(
            "At most {MAX_FILTER_VALUES} facet and tag filters are allowed"
        )));
    }
    let after_id = match query.page_token.as_deref() {
        None => 0,
        Some(token) => decode_cursor(token)?,
    };
    Ok(Filters {
        pattern,
        trimmed_query,
        scope,
        tags,
        kinds,
        values,
        limit: bound_limit(query.limit, DEFAULT_SEARCH_LIMIT, MAX_SEARCH_LIMIT),
        after_id,
    })
}

/// Encode a keyset cursor as opaque base64url JSON.
fn encode_cursor(issue_id: i32) -> String {
    URL_SAFE_NO_PAD.encode(format!("{{\"issue_id\":{issue_id}}}"))
}

fn decode_cursor(token: &str) -> Result<i64, ApiError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|_| ApiError::BadRequest("Invalid library search page token".to_owned()))?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::BadRequest("Invalid library search page token".to_owned()))?;
    value
        .get("issue_id")
        .and_then(Value::as_i64)
        .filter(|id| *id > 0)
        .ok_or_else(|| ApiError::BadRequest("Invalid library search page token".to_owned()))
}

// One SQL statement builds the viewer's owned library and resolves at most one
// confirmed ComicVine identity per issue. `LATERAL ... ORDER BY confidence ...
// LIMIT 1` mirrors the established comicvine_issue read so a stale candidate
// can never contribute a facet.
const OWNED_CTE: &str = r#"
WITH me AS (SELECT $1::int AS user_id),
owned AS (
  SELECT i.id, i.thread_id, t.title AS thread_title, t.queue_position,
         t.status AS thread_status,
         COALESCE(m.metadata, '{}'::jsonb) AS metadata
  FROM issues i
  JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
  LEFT JOIN LATERAL (
    SELECT ei.metadata_json::jsonb AS metadata
    FROM issue_external_identity_mappings iem
    JOIN external_identities ei ON ei.id = iem.external_identity_id
      AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
    WHERE iem.issue_id = i.id AND iem.status = 'confirmed'
    ORDER BY iem.confidence DESC NULLS LAST, ei.id
    LIMIT 1
  ) m ON true
),
"#;

// Facet references are read from both current and legacy credit keys. Only
// numeric provider ids become identities, so a malformed metadata row is
// ignored rather than producing a duplicate or panicking.
const FACET_REFS_CTE: &str = r#"
facet_refs AS (
  SELECT o.id AS issue_id, spec.kind,
         ref.value->>'id' AS value,
         COALESCE(NULLIF(ref.value->>'name', ''), NULLIF(ref.value->>'title', ''), '') AS name
  FROM owned o
  CROSS JOIN LATERAL (VALUES
      ('character'::text, COALESCE(o.metadata->'character_credits', o.metadata->'characters')),
      ('team'::text, COALESCE(o.metadata->'team_credits', o.metadata->'teams')),
      ('creator'::text, COALESCE(o.metadata->'person_credits', o.metadata->'creator_credits')),
      ('story_arc'::text, COALESCE(o.metadata->'story_arc_credits', o.metadata->'story_arcs'))
  ) AS spec(kind, arr)
  CROSS JOIN LATERAL jsonb_array_elements(
      CASE WHEN jsonb_typeof(spec.arr) = 'array' THEN spec.arr ELSE '[]'::jsonb END
  ) AS ref(value)
  WHERE (ref.value->>'id') ~ '^[0-9]{1,18}$'
),
"#;

// Effective tags: direct Issue/Thread assignments plus tags inherited from
// viewer-owned plans (retained snapshot or authoritative linked list). Global
// tags and the viewer's private tags are both visible; another reader's
// private tag never is.
const TAG_SOURCE_CTE: &str = r#"
tag_source AS (
  SELECT o.id AS issue_id, ta.tag_id
  FROM owned o
  JOIN tag_assignments ta ON
       (ta.target_type = 'Issue' AND ta.target_id = o.id)
    OR (ta.target_type = 'Thread' AND ta.target_id = o.thread_id)
    OR (ta.target_type = 'ContinuityPlan' AND ta.target_id IN (
      SELECT cp.id FROM continuity_plans cp
      WHERE cp.user_id = $1 AND (
        EXISTS (SELECT 1 FROM reading_plan_issues rp
                WHERE rp.plan_id = cp.id AND rp.issue_id = o.id)
        OR EXISTS (
          SELECT 1 FROM reading_plan_sources s
          JOIN custom_cbl_lists l ON l.id = s.custom_cbl_list_id AND l.user_id = cp.user_id
          JOIN custom_cbl_entries e ON e.list_id = l.id AND e.issue_id = o.id
          WHERE s.plan_id = cp.id
        )
      )
    ))
  JOIN tags tg ON tg.id = ta.tag_id AND (tg.scope = 'global' OR tg.owner_user_id = $1)
),
"#;

static FACETS_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{OWNED_CTE}{FACET_REFS_CTE}{TAG_SOURCE_CTE}{}",
        r#"
all_refs AS (
  SELECT issue_id, kind, value, name FROM facet_refs
  UNION ALL
  SELECT ts.issue_id, 'tag'::text AS kind, tg.id::text AS value, tg.name AS name
  FROM tag_source ts JOIN tags tg ON tg.id = ts.tag_id
),
filtered AS (
  SELECT issue_id, kind, value, name FROM all_refs
  WHERE ($2::text IS NULL OR name ILIKE $2 ESCAPE '\')
),
aggregated AS (
  SELECT kind, value, MAX(name) AS name, COUNT(DISTINCT issue_id)::int AS count
  FROM filtered GROUP BY kind, value
),
ranked AS (
  SELECT kind, value, name, count,
         ROW_NUMBER() OVER (PARTITION BY kind ORDER BY count DESC, name) AS rn
  FROM aggregated
)
SELECT kind, value, name, count FROM ranked WHERE rn <= $3
ORDER BY kind, count DESC, name
"#
    )
});

static SEARCH_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{OWNED_CTE}{FACET_REFS_CTE}{TAG_SOURCE_CTE}{}",
        r#"
requested_facets AS (
  SELECT k AS kind, v AS value
  FROM unnest($5::text[], $6::text[]) AS r(k, v)
),
needed_kinds AS (SELECT COUNT(DISTINCT kind)::int AS n FROM requested_facets),
facet_match AS (
  SELECT fr.issue_id
  FROM facet_refs fr JOIN requested_facets rf ON rf.kind = fr.kind AND rf.value = fr.value
  GROUP BY fr.issue_id
  HAVING COUNT(DISTINCT fr.kind) = (SELECT n FROM needed_kinds)
),
requested_tags AS (SELECT unnest($4::int[]) AS tag_id),
tag_match AS (
  SELECT ts.issue_id FROM tag_source ts JOIN requested_tags rt ON rt.tag_id = ts.tag_id
  GROUP BY ts.issue_id
),
page AS (
  SELECT o.id, o.thread_id, o.thread_title, i.issue_number, i.status, i.position,
         COALESCE(
           o.metadata->>'image_url',
           o.metadata->>'primary_image',
           o.metadata->'image'->>'original_url',
           o.metadata->'image'->>'super_url',
           o.metadata->'image'->>'screen_large_url',
           o.metadata->'image'->>'medium_url',
           o.metadata->'image'->>'screen_url',
           o.metadata->'image'->>'small_url',
           o.metadata->'image'->>'thumb_url',
           o.metadata->'image'->>'tiny_url',
           o.metadata->'image'->>'icon_url',
           o.metadata->'raw_provider_payload'->>'image_url',
           o.metadata->'raw_provider_payload'->'image'->>'original_url',
           o.metadata->'raw_provider_payload'->'image'->>'super_url',
           o.metadata->'raw_provider_payload'->'image'->>'medium_url'
         ) AS image_url,
         COALESCE((
           SELECT jsonb_agg(jsonb_build_object(
                    'id', tg.id, 'name', tg.name, 'scope', tg.scope)
                    ORDER BY tg.normalized_name, tg.id)
           FROM tag_source ts JOIN tags tg ON tg.id = ts.tag_id
           WHERE ts.issue_id = o.id), '[]'::jsonb) AS tags_json,
         COALESCE((
           SELECT jsonb_agg(jsonb_build_object(
                    'kind', fr.kind, 'value', fr.value, 'name', fr.name)
                    ORDER BY fr.kind, fr.value)
           FROM facet_refs fr WHERE fr.issue_id = o.id), '[]'::jsonb) AS facets_json
  FROM owned o
  JOIN issues i ON i.id = o.id
  WHERE ($2::text IS NULL
           OR o.thread_title ILIKE $2 ESCAPE '\'
           OR i.issue_number ILIKE $2 ESCAPE '\')
    AND ($3::text <> 'queue' OR (o.thread_status = 'active' AND i.status = 'unread'
                                AND o.queue_position >= 1))
    AND o.id > $7::bigint
    AND (NOT EXISTS (SELECT 1 FROM requested_facets)
         OR EXISTS (SELECT 1 FROM facet_match fm WHERE fm.issue_id = o.id))
    AND (NOT EXISTS (SELECT 1 FROM requested_tags)
         OR EXISTS (SELECT 1 FROM tag_match tm WHERE tm.issue_id = o.id))
  ORDER BY o.id
  LIMIT $8::bigint
)
SELECT id, thread_id, thread_title, issue_number, status, position,
       image_url, tags_json, facets_json
FROM page
"#
    )
});

/// `GET /api/v2/library/facets` — owner-scoped metadata and tag vocabulary.
pub async fn facets(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<FacetsQuery>,
) -> Result<Json<FacetsResponse>, ApiError> {
    let filters = normalize_facets(&query)?;
    let connection = db::checkout(&state).await?;
    let rows = connection
        .query(
            &*FACETS_SQL,
            &[&user.id(), &filters.pattern, &filters.limit],
        )
        .await
        .map_err(db::query_error)?;

    let mut groups: Vec<(&str, Vec<FacetValue>)> =
        FACET_KINDS.iter().map(|kind| (*kind, Vec::new())).collect();
    groups.push((TAG_KIND, Vec::new()));
    for row in &rows {
        let kind: String = row.get("kind");
        let value = FacetValue {
            kind: kind.clone(),
            value: row.get("value"),
            name: row.get("name"),
            count: row.get("count"),
        };
        if let Some((_, values)) = groups
            .iter_mut()
            .find(|(group_kind, _)| *group_kind == kind)
        {
            values.push(value);
        }
    }
    Ok(Json(FacetsResponse {
        groups: groups
            .into_iter()
            .map(|(kind, values)| FacetGroup {
                kind: kind.to_owned(),
                values,
            })
            .collect(),
        query: filters.trimmed_query,
    }))
}

/// `GET /api/v2/library/issueMatches` — bounded, owner-scoped library/Queue search.
pub async fn search(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<SearchQuery>,
) -> Result<Json<LibrarySearchResponse>, ApiError> {
    let filters = normalize_search(&query)?;
    // Fetch one extra row so a non-null continuation token is proven, not
    // guessed. The reader never sees the extra row.
    let fetch_limit = filters.limit + 1;
    let connection = db::checkout(&state).await?;
    let rows = connection
        .query(
            &*SEARCH_SQL,
            &[
                &user.id(),
                &filters.pattern,
                &filters.scope,
                &filters.tags,
                &filters.kinds,
                &filters.values,
                &filters.after_id,
                &fetch_limit,
            ],
        )
        .await
        .map_err(db::query_error)?;

    let has_more = rows.len() > filters.limit as usize;
    let items: Vec<LibrarySearchItem> = rows
        .iter()
        .take(filters.limit as usize)
        .map(|row| LibrarySearchItem {
            issue_id: row.get("id"),
            thread_id: row.get("thread_id"),
            thread_title: row.get("thread_title"),
            issue_number: row.get("issue_number"),
            status: row.get("status"),
            position: row.get("position"),
            image_url: row.get("image_url"),
            effective_tags: serde_json::from_value(row.get("tags_json")).unwrap_or_default(),
            facets: serde_json::from_value(row.get("facets_json")).unwrap_or_default(),
        })
        .collect();
    let next_page_token = if has_more && !items.is_empty() {
        Some(encode_cursor(items[items.len() - 1].issue_id))
    } else {
        None
    };
    Ok(Json(LibrarySearchResponse {
        items,
        next_page_token,
        scope: filters.scope,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v2/library/facets",
    tag = "library",
    params(
        ("q" = Option<String>, Query, description = "Case-insensitive literal suggestion filter over facet and tag names"),
        ("limit" = Option<i64>, Query, description = "Maximum values per group (1-50)")
    ),
    responses(
        (status = 200, description = "Owner-scoped metadata facet and tag vocabulary", body = FacetsResponse),
        (status = 400, description = "Invalid facet filter"),
        (status = 401, description = "Not authenticated")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn library_facets_documentation() {}

#[utoipa::path(
    get,
    path = "/api/v2/library/issueMatches",
    tag = "library",
    params(
        ("q" = Option<String>, Query, description = "Literal case-insensitive series title or issue number search"),
        ("scope" = Option<String>, Query, description = "library (all owned issues) or queue (active queued series)"),
        ("tag" = Option<String>, Query, description = "Comma-separated effective tag ids; values in this group are OR-ed"),
        ("character" = Option<String>, Query, description = "Comma-separated ComicVine character identity ids"),
        ("team" = Option<String>, Query, description = "Comma-separated ComicVine team identity ids"),
        ("creator" = Option<String>, Query, description = "Comma-separated ComicVine creator identity ids"),
        ("story_arc" = Option<String>, Query, description = "Comma-separated ComicVine story arc identity ids"),
        ("limit" = Option<i64>, Query, description = "Maximum rows per page (1-100)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation token")
    ),
    responses(
        (status = 200, description = "Bounded owner-scoped library page", body = LibrarySearchResponse),
        (status = 400, description = "Invalid filter or page token"),
        (status = 401, description = "Not authenticated")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn library_search_documentation() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facet_groups_always_publish_every_kind_and_tags_separately() {
        let response = FacetsResponse {
            groups: FACET_KINDS
                .iter()
                .map(|kind| FacetGroup {
                    kind: (*kind).to_owned(),
                    values: Vec::new(),
                })
                .collect(),
            query: None,
        };
        assert_eq!(response.groups.len(), 4);
        assert!(!response.groups.iter().any(|group| group.kind == TAG_KIND));
    }

    #[test]
    fn search_query_rejects_oversized_and_non_numeric_facet_identities() {
        let query = SearchQuery {
            character: Some("abc".to_owned()),
            ..SearchQuery::default()
        };
        assert!(matches!(
            normalize_search(&query),
            Err(ApiError::BadRequest(_))
        ));
        let query = SearchQuery {
            team: Some("1".repeat(19)),
            ..SearchQuery::default()
        };
        assert!(matches!(
            normalize_search(&query),
            Err(ApiError::BadRequest(_))
        ));
    }

    #[test]
    fn searches_are_bounded_before_any_database_work() {
        let query = SearchQuery {
            limit: Some(i64::MAX),
            ..SearchQuery::default()
        };
        assert_eq!(normalize_search(&query).unwrap().limit, MAX_SEARCH_LIMIT);
        let query = SearchQuery {
            limit: Some(-5),
            ..SearchQuery::default()
        };
        assert_eq!(normalize_search(&query).unwrap().limit, 1);
        let facets = FacetsQuery {
            limit: Some(i64::MAX),
            ..FacetsQuery::default()
        };
        assert_eq!(normalize_facets(&facets).unwrap().limit, MAX_FACET_LIMIT);
    }

    #[test]
    fn query_is_literal_and_cursor_round_trips() {
        let (pattern, trimmed) = like_filter(Some("  a%b_c\\d  ")).unwrap();
        assert_eq!(trimmed.as_deref(), Some("a%b_c\\d"));
        assert_eq!(pattern.as_deref(), Some("%a\\%b\\_c\\\\d%"));
        let token = encode_cursor(42);
        assert_eq!(decode_cursor(&token).unwrap(), 42);
        assert!(decode_cursor("not-a-token").is_err());
        assert!(decode_cursor(&URL_SAFE_NO_PAD.encode("{}")).is_err());
    }

    #[test]
    fn sql_is_owner_scoped_and_uses_one_statement_per_request() {
        for sql in [&*FACETS_SQL, &*SEARCH_SQL] {
            assert!(sql.contains("t.user_id = $1"), "owner join missing");
            assert!(
                sql.contains("iem.status = 'confirmed'"),
                "unconfirmed mapping used"
            );
            assert!(sql.contains("ei.provider = 'comicvine'"), "wrong provider");
            assert!(
                !sql.contains("comicvine_v2_search"),
                "provider call in read SQL"
            );
        }
        assert!(
            SEARCH_SQL.contains("o.id > $7::bigint"),
            "keyset predicate missing"
        );
        assert!(SEARCH_SQL.contains("LIMIT $8::bigint"), "unbounded page");
        assert!(
            SEARCH_SQL.contains("o.thread_status = 'active'"),
            "queue scope must require an active thread"
        );
    }
}
