//! Bounded reader-owned ambient cover references: `GET /api/v2/ambientCovers`.
//!
//! The ambient gallery is decoration, so it gets its own compact projection
//! instead of borrowing creator-leaderboard scenes: one page of stored covers
//! for issues the signed-in reader has read or rated. Every row is owner-scoped
//! through `threads.user_id`, resolves the same canonical provider cover as the
//! rest of the app ([`crate::issue_cover`]), and never proxies image bytes or
//! calls ComicVine.
//!
//! Pages are keyset-paginated over a seeded deterministic order
//! (`md5(seed:issue_id)`). The opaque cursor carries the seed plus the last
//! order key, so a traversal is stable across requests: continuation advances,
//! exhaustion is idempotent, and a client cannot accidentally mix seeds. Cover
//! URLs are normalized and deduplicated over the whole traversal before the page
//! limit is applied, so repeated provider art never consumes a page slot while
//! distinct art exists.

use crate::{
    auth::AuthenticatedUser,
    db::{checkout, query_error},
    issue_cover, ApiError, AppState,
};
use axum::{
    extract::{Query, State},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, LazyLock};
use utoipa::{IntoParams, ToSchema};

/// Hard page bound from the issue contract.
pub const MAX_REFERENCES: i64 = 64;
/// The default page is also the maximum: the gallery only asks for what a
/// viewport can use, and the bound is enforced before SQL.
const DEFAULT_REFERENCES: i64 = 64;
/// Cursor format version. Bump only with a compatible decode path.
const CURSOR_VERSION: &str = "1";

/// Query parameters for one ambient cover page.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AmbientCoversQuery {
    /// References per page, `1..=64`. Defaults to 64.
    pub limit: Option<i64>,
    /// Opaque continuation token from a previous `next_cursor`.
    pub cursor: Option<String>,
    /// Stable traversal seed. Defaults to 0; with a cursor it must match.
    pub seed: Option<u64>,
}

/// One compact cover reference. No title, rating or issue payload is copied
/// here: the ambient canvas only needs identity and art.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct AmbientCoverReference {
    /// Owned issue id.
    pub issue_id: i64,
    /// Direct provider URL for compact art, never proxied or rehosted.
    pub cover_url: String,
}

/// One bounded page of ambient cover references.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct AmbientCoversPage {
    /// Distinct references, at most [`MAX_REFERENCES`].
    pub references: Vec<AmbientCoverReference>,
    /// Opaque continuation token, or `null` at stable exhaustion.
    pub next_cursor: Option<String>,
}

fn bad_request(detail: impl Into<String>) -> ApiError {
    ApiError::BadRequest(detail.into())
}

/// Validate the request-supplied page size before it reaches SQL.
fn page_limit(value: Option<i64>) -> Result<i64, ApiError> {
    match value {
        None => Ok(DEFAULT_REFERENCES),
        Some(limit) if (1..=MAX_REFERENCES).contains(&limit) => Ok(limit),
        Some(_) => Err(bad_request(format!(
            "limit must be between 1 and {MAX_REFERENCES}"
        ))),
    }
}

/// Encode the last returned row as an opaque continuation token.
fn encode_cursor(seed: u64, sort_key: &str, issue_id: i64) -> String {
    URL_SAFE_NO_PAD.encode(format!("{CURSOR_VERSION}:{seed}:{sort_key}:{issue_id}"))
}

/// Decode and strictly validate a continuation token.
fn decode_cursor(value: &str) -> Result<(u64, String, i64), ApiError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(value.trim())
        .map_err(|_| bad_request("Invalid cursor"))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| bad_request("Invalid cursor"))?;
    let mut parts = text.split(':');
    let version = parts.next().unwrap_or_default();
    if version != CURSOR_VERSION {
        return Err(bad_request("Unsupported cursor version"));
    }
    let seed = parts
        .next()
        .ok_or_else(|| bad_request("Invalid cursor"))?
        .parse::<u64>()
        .map_err(|_| bad_request("Invalid cursor"))?;
    let sort_key = parts
        .next()
        .ok_or_else(|| bad_request("Invalid cursor"))?
        .to_owned();
    if sort_key.len() != 32
        || !sort_key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(bad_request("Invalid cursor"));
    }
    let issue_id = parts
        .next()
        .ok_or_else(|| bad_request("Invalid cursor"))?
        .parse::<i64>()
        .map_err(|_| bad_request("Invalid cursor"))?;
    if issue_id <= 0 || parts.next().is_some() {
        return Err(bad_request("Invalid cursor"));
    }
    Ok((seed, sort_key, issue_id))
}

/// One bounded set-based page.
///
/// `candidate_issues` keeps only owned, unmerged read/rated issues with a
/// confirmed provider mapping and a non-blank stored cover. `canonical` picks
/// one deterministic issue per distinct compact URL, so URL/ID repetition is
/// impossible within a traversal. The seeded order is a hash of the issue id,
/// and the cursor compares the composite `(sort_key, issue_id)` so ties and
/// continuation are stable.
static AMBIENT_COVERS_SQL: LazyLock<String> = LazyLock::new(|| {
    let cover = issue_cover::cover_sql("x.metadata_json");
    format!(
        r#"
WITH candidate_issues AS (
    SELECT i.id::bigint AS issue_id,
           -- Match coverUrlForDisplay(url, 'compact') before deduplication:
           -- size variants share pixels. Preserve unknown hosts, crops and query strings.
           regexp_replace(
               mapping.cover_url,
               '^(https?://comicvine[.]gamespot[.]com/(?:[^/?#]+/)*uploads/)(?:original|scale_large|scale_medium)/',
               '\1scale_small/'
           ) AS cover_url
    FROM issues i
    JOIN threads t ON t.id = i.thread_id
    JOIN LATERAL (
        SELECT {cover} AS cover_url
        FROM issue_external_identity_mappings m
        JOIN external_identities x ON x.id = m.external_identity_id
        WHERE m.issue_id = i.id
          AND x.entity_type = 'issue'
          AND m.status = 'confirmed'
          AND lower(x.provider) IN ('comicvine', 'comic_vine')
        ORDER BY m.confidence DESC NULLS LAST, m.updated_at DESC, m.id DESC
        LIMIT 1
    ) mapping ON true
    WHERE t.user_id = $1
      AND i.merged_into_issue_id IS NULL
      AND (
          i.status = 'read'
          OR EXISTS (
              SELECT 1
              FROM events ev
              WHERE ev.issue_id = i.id
                AND ev.user_id = $1
                AND ev.type = 'rate'
                AND ev.rating IS NOT NULL
                AND ev.context->>'undone_by_snapshot_id' IS NULL
          )
      )
      AND mapping.cover_url ~* '^https?://[^/?#[:space:]]+/[^[:space:]]+$'
),
canonical AS (
    SELECT DISTINCT ON (cover_url) issue_id, cover_url
    FROM candidate_issues
    ORDER BY cover_url, issue_id
),
ordered AS (
    SELECT issue_id,
           cover_url,
           md5($2::text || ':' || issue_id::text) AS sort_key
    FROM canonical
)
SELECT issue_id, cover_url, sort_key
FROM ordered
WHERE $3::text IS NULL
   OR (sort_key, issue_id) > ($3::text, $4::bigint)
ORDER BY sort_key, issue_id
LIMIT $5
"#
    )
});

/// Return one bounded page of the reader's stored ambient cover references.
pub async fn ambient_covers(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<AmbientCoversQuery>,
) -> Result<Json<AmbientCoversPage>, ApiError> {
    let limit = page_limit(query.limit)?;
    let (seed, cursor_key, cursor_issue) = match query
        .cursor
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(raw) => {
            let (cursor_seed, sort_key, issue_id) = decode_cursor(raw)?;
            if query.seed.is_some_and(|seed| seed != cursor_seed) {
                return Err(bad_request("seed must match the cursor seed"));
            }
            (cursor_seed, Some(sort_key), Some(issue_id))
        }
        None => (query.seed.unwrap_or(0), None, None),
    };

    let connection = checkout(&state).await?;
    let rows = connection
        .query(
            AMBIENT_COVERS_SQL.as_str(),
            &[
                &user.id(),
                &seed.to_string(),
                &cursor_key,
                &cursor_issue,
                &(limit + 1),
            ],
        )
        .await
        .map_err(query_error)?;

    let has_more = rows.len() as i64 > limit;
    let mut references = Vec::with_capacity(limit as usize);
    let mut last: Option<(String, i64)> = None;
    for row in rows.into_iter().take(limit as usize) {
        let issue_id: i64 = row.get(0);
        let cover_url: String = row.get(1);
        let sort_key: String = row.get(2);
        last = Some((sort_key, issue_id));
        references.push(AmbientCoverReference {
            issue_id,
            cover_url,
        });
    }
    let next_cursor = if has_more {
        last.map(|(sort_key, issue_id)| encode_cursor(seed, &sort_key, issue_id))
    } else {
        None
    };

    Ok(Json(AmbientCoversPage {
        references,
        next_cursor,
    }))
}

// ---------------------------------------------------------------------------
// OpenAPI documentation-only operation
// ---------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/api/v2/ambientCovers",
    tag = "ambient-covers",
    params(AmbientCoversQuery),
    responses(
        (status = 200, description = "Bounded reader-owned ambient cover references", body = AmbientCoversPage),
        (status = 400, description = "Invalid limit, seed or continuation cursor"),
        (status = 401, description = "Not authenticated")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn ambient_covers_documentation() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_limit_is_bounded() {
        assert_eq!(page_limit(None).unwrap(), MAX_REFERENCES);
        assert_eq!(page_limit(Some(1)).unwrap(), 1);
        assert_eq!(page_limit(Some(MAX_REFERENCES)).unwrap(), MAX_REFERENCES);
        for invalid in [0, -1, MAX_REFERENCES + 1, i64::MAX] {
            assert!(page_limit(Some(invalid)).is_err(), "{invalid} must fail");
        }
    }

    #[test]
    fn cursor_round_trips_and_rejects_tampering() {
        let key = "0123456789abcdef0123456789abcdef";
        let encoded = encode_cursor(42, key, 7);
        assert_eq!(decode_cursor(&encoded).unwrap(), (42, key.to_owned(), 7));

        for invalid in [
            String::new(),
            "not-base64!".to_owned(),
            URL_SAFE_NO_PAD.encode("2:42:0123456789abcdef0123456789abcdef:7"),
            URL_SAFE_NO_PAD.encode("1:not-a-seed:0123456789abcdef0123456789abcdef:7"),
            URL_SAFE_NO_PAD.encode("1:42:short:7"),
            URL_SAFE_NO_PAD.encode("1:42:0123456789ABCDEF0123456789abcdef:7"),
            URL_SAFE_NO_PAD.encode("1:42:0123456789abcdef0123456789abcdef:0"),
            URL_SAFE_NO_PAD.encode("1:42:0123456789abcdef0123456789abcdef:7:extra"),
        ] {
            assert!(decode_cursor(&invalid).is_err(), "{invalid} must fail");
        }
    }
}
