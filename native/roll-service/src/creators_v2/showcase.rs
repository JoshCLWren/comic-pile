//! Bounded read-only creator showcase projection: `GET /api/v2/creators/showcase`.
//!
//! Returns up to two creator scenes (up to 64 rated issues each, at most
//! 128 distinct issues total) plus an unranked mixed-collection fallback scene
//! capped at six issues within that 128-issue budget. Creators come in a
//! seed-stable shuffled order, two scenes a page: `seed` repeats an order and
//! `next_page_token` walks it until every creator with usable art has exhibited
//! once (#6867). Scenes are independent exhibitions:
//! a shared issue or cover may appear in more than one creator's scene, and
//! issue/cover distinctness applies only within a single scene (#6862). A
//! ranked scene shows only issues with a usable stored cover: missing and
//! repeated art is skipped and later issues fill the slot, and a creator with
//! no usable art gives its place to the next eligible creator (#6864).
//!
//! Exhibition eligibility (#7223) begins at six distinct personally rated
//! issues with a verified exhibiting credit (writer, artist, penciler, inker,
//! colorist, letterer or cover) AND six distinct usable covers whose display
//! URLs normalize to six distinct values (provider size aliases cannot count
//! twice). Each distinct canonical rated issue counts once per creator; the
//! same qualifying population feeds the scene's full-population average,
//! rated count, credited-role union and ranked covers. A creator below either
//! floor never exhibits, and the traversal continues past them. The fallback
//! still draws from issues and covers not shown in any ranked scene.
//!
//! All heavy lifting runs inside one request-local transaction in set-based
//! SQL (#8355): the identity-deduped fold, eligibility and floors, the seeded
//! traversal order, cover election and deduplication, and the requested page.
//! The handler only resolves the reader, the day-local freshness key, the
//! page budget, and assembles the response. Exhibition statistics are
//! showcase-specific and leave the canonical headline-only detail/analytics
//! semantics untouched. Never computes averages from the sampled covers,
//! makes no ComicVine calls, and does no image proxying.

use crate::{
    db::{checkout, query_error},
    issue_cover, ApiError, AppState,
};
use axum::{
    extract::{rejection::QueryRejection, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};
use utoipa::{IntoParams, ToSchema};

mod cache;
mod covers;
mod day;
mod fallback;
mod order;
#[cfg(test)]
mod tests;

use covers::{display_cover_url, usable_cover};
use day::{local_day_clock, reader_timezone};
use fallback::{scene_display_cover_urls, select_fallback_issues};
use showcase_sql::{
    COVERAGE_TOTAL_SQL, COVERS_CREATE_SQL, FALLBACK_CANDIDATES_SQL, FOLD_PAIRS_AS, FOLD_PAIRS_SQL,
    SCENES_SQL, TEMP_FUNCTIONS_SQL, WINNERS_SQL, WINNER_STATS_SQL,
};

use super::showcase_functions;
use super::showcase_sql;

/// Paging for the shuffled exhibition (#6867). Send `seed` to repeat an
/// order; send the previous response's `next_page_token` for the next page.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CreatorShowcaseQuery {
    /// Shuffle seed; the server picks one when neither this nor a token is sent.
    pub seed: Option<u32>,
    /// Opaque cursor from a previous response's `next_page_token`.
    pub page_token: Option<String>,
}

/// A creator scene issue: display identity, personal rating and stored cover.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct CreatorShowcaseIssue {
    pub issue_id: i64,
    pub issue_number: String,
    pub thread_id: i64,
    pub thread_title: String,
    /// Personal rating; omitted entirely (not serialized as `null`) when the
    /// issue is unrated, so an all-unrated fallback carries no rating fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_rating: Option<f64>,
    pub cover_url: Option<String>,
}

/// One ranked creator scene.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct CreatorShowcaseScene {
    pub canonical_creator_key: String,
    pub display_name: String,
    /// Full-population mean of the qualifying rated population (#7223);
    /// every eligible creator carries at least six ratings, so a ranked
    /// scene always has one.
    #[schema(required)]
    pub average_rating: Option<f64>,
    /// Size of the full qualifying population (#7223), not the displayed
    /// cover count.
    pub ratings_count: i64,
    /// Normalized credit roles over the full qualifying population, stable
    /// order and deduplicated (#7223). Never inferred from names or
    /// biographies.
    pub credited_roles: Vec<String>,
    pub coverage: super::CreatorSummaryCoverage,
    pub issues: Vec<CreatorShowcaseIssue>,
}

/// Unranked mixed-collection fallback scene.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct CreatorShowcaseFallback {
    pub issues: Vec<CreatorShowcaseIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct CreatorShowcaseResponse {
    pub scenes: Vec<CreatorShowcaseScene>,
    pub fallback: CreatorShowcaseFallback,
    /// The seed this page's order came from.
    pub seed: u32,
    /// Cursor for the next page; `null` once every eligible creator was reached.
    pub next_page_token: Option<String>,
}

const MAX_SCENES: usize = 2;
const MAX_ISSUES_PER_SCENE: usize = 64;
const MAX_DISTINCT_ISSUES: usize = 128;
/// The unranked fallback keeps its original six-issue cap.
const MAX_FALLBACK_ISSUES: usize = 6;

/// Load cover URLs for the given issue IDs in one bounded set-based query.
async fn load_covers(
    state: &AppState,
    user_id: i32,
    issue_ids: &[i64],
) -> Result<HashMap<i64, Option<String>>, ApiError> {
    if issue_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let connection = checkout(state).await?;
    // #7875: read the typed column filled at import (#7577), not the archive
    // `metadata_json`. A LEFT JOIN keeps the elected mapping the same when its
    // identity has no typed row.
    let cover = issue_cover::typed_cover_sql("cv.cover_image_url");
    let sql = format!(
        "SELECT i.id::bigint, mapping.cover_url
         FROM issues i
         JOIN threads t ON t.id = i.thread_id
         LEFT JOIN LATERAL (
             SELECT {cover} AS cover_url
             FROM issue_external_identity_mappings m
             JOIN external_identities x ON x.id = m.external_identity_id
             LEFT JOIN comicvine_issues cv ON cv.external_identity_id = x.id
             WHERE m.issue_id = i.id
               AND x.entity_type = 'issue'
               AND m.status = 'confirmed'
               AND x.provider = 'comicvine'
             ORDER BY (m.status = 'confirmed') DESC, m.confidence DESC NULLS LAST,
                      m.updated_at DESC, m.id DESC
             LIMIT 1
         ) mapping ON true
         WHERE t.user_id = $1 AND i.id = ANY($2::bigint[])
         ORDER BY i.id::bigint",
    );
    let rows = connection
        .query(sql.as_str(), &[&user_id, &issue_ids])
        .await
        .map_err(query_error)?;
    let mut covers: HashMap<i64, Option<String>> = HashMap::new();
    for row in rows {
        let id: i64 = row.get(0);
        let cover_url: Option<String> = row.try_get(1).ok().flatten();
        covers.insert(id, cover_url);
    }
    for id in issue_ids {
        covers.entry(*id).or_insert(None);
    }
    Ok(covers)
}

/// One staged fold of the reader-scoped library inside a request-local
/// transaction. Every query after the fold reads only the temp tables, so
/// the wire carries the requested page, nothing more.
struct ShowcaseStage {
    coverage: super::CreatorSummaryCoverage,
    total_qualifying: usize,
    winners: Vec<Winner>,
    scenes: Vec<CreatorShowcaseScene>,
    fallback_candidates: Vec<CreatorShowcaseIssue>,
}

/// One winning creator, in seeded traversal order.
#[derive(Debug)]
struct Winner {
    /// Absolute position in the seeded order, one-based (SQL `row_number`).
    rn: i64,
    creator_id: i64,
    ratings_count: i64,
    rating_sum: f64,
}

/// Run the set-based fold and read back only the requested page.
async fn stage_showcase(
    state: &AppState,
    user_id: i32,
    cursor_seed: u32,
    cursor_offset: usize,
) -> Result<ShowcaseStage, ApiError> {
    let mut connection = checkout(state).await?;
    // Same reasoning as the library loader: these are short-lived bounded
    // reads with many small statements; JIT compilation would cost more than
    // it saves (#8294). `SET LOCAL` dies with the transaction.
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let connection = &*transaction;
    connection
        .batch_execute(showcase_functions::TEMP_FUNCTIONS_SQL)
        .await
        .map_err(query_error)?;
    connection
        .batch_execute(&format!("{FOLD_PAIRS_SQL} AS\n{FOLD_PAIRS_AS}"))
        .await
        .map_err(query_error)?;
    connection
        .batch_execute(COVERS_CREATE_SQL)
        .await
        .map_err(query_error)?;

    let coverage_row = connection
        .query_one(COVERAGE_TOTAL_SQL, &[])
        .await
        .map_err(query_error)?;
    let rated_total: i64 = coverage_row.get(0);
    let rated_with: i64 = coverage_row.get(1);
    let read_unrated_total: i64 = coverage_row.get(2);
    let read_unrated_with: i64 = coverage_row.get(3);
    let unread_total: i64 = coverage_row.get(4);
    let unread_with: i64 = coverage_row.get(5);
    let total_qualifying: i64 = coverage_row.get(6);
    let coverage = super::CreatorSummaryCoverage {
        rated_issues_total: rated_total,
        rated_issues_with_creator_metadata: rated_with,
        ratings_complete: rated_with >= rated_total,
        read_unrated_issues_total: read_unrated_total,
        read_unrated_issues_with_creator_metadata: read_unrated_with,
        read_unrated_complete: read_unrated_with >= read_unrated_total,
        unread_issues_total: unread_total,
        unread_issues_with_creator_metadata: unread_with,
        upcoming_complete: unread_with >= unread_total,
    };

    let seed_text = cursor_seed.to_string();
    let offset = cursor_offset as i64;
    let winner_rows = connection
        .query(WINNERS_SQL, &[&seed_text, &offset])
        .await
        .map_err(query_error)?;
    let winners: Vec<Winner> = winner_rows
        .iter()
        .map(|row| Winner {
            rn: row.get(0),
            creator_id: row.get(2),
            ratings_count: row.get(3),
            rating_sum: row.get(4),
        })
        .collect();
    let winner_ids: Vec<i64> = winners.iter().map(|winner| winner.creator_id).collect();

    let stats = connection
        .query(WINNER_STATS_SQL, &[&winner_ids])
        .await
        .map_err(query_error)?;
    let mut roles_by_creator: HashMap<i64, Vec<String>> = HashMap::new();
    let mut name_by_creator: HashMap<i64, String> = HashMap::new();
    for row in stats {
        roles_by_creator.insert(row.get(0), row.get(1));
        name_by_creator.insert(row.get(0), row.get(2));
    }

    let scene_rows = connection
        .query(SCENES_SQL, &[&winner_ids, &seed_text])
        .await
        .map_err(query_error)?;
    let mut issues_by_creator: HashMap<i64, Vec<CreatorShowcaseIssue>> = HashMap::new();
    for row in scene_rows {
        let creator_id: i64 = row.get(0);
        issues_by_creator
            .entry(creator_id)
            .or_default()
            .push(CreatorShowcaseIssue {
                issue_id: row.get(1),
                issue_number: row.get::<_, String>(2),
                thread_id: row.get(3),
                thread_title: row.get(4),
                effective_rating: Some(row.get(5)),
                cover_url: Some(row.get(6)),
            });
    }

    let scenes: Vec<CreatorShowcaseScene> = winners
        .iter()
        .map(|winner| CreatorShowcaseScene {
            canonical_creator_key: format!("creator:{}", winner.creator_id),
            display_name: name_by_creator.remove(&winner.creator_id).unwrap_or_default(),
            average_rating: Some(super::round2(winner.rating_sum / winner.ratings_count as f64)),
            ratings_count: winner.ratings_count,
            credited_roles: roles_by_creator.remove(&winner.creator_id).unwrap_or_default(),
            coverage: coverage.clone(),
            issues: issues_by_creator.remove(&winner.creator_id).unwrap_or_default(),
        })
        .collect();

    let scene_issue_ids: BTreeSet<i64> = scenes
        .iter()
        .flat_map(|scene| scene.issues.iter().map(|issue| issue.issue_id))
        .collect();
    let scene_ids: Vec<i64> = scene_issue_ids.iter().copied().collect();
    let max_distinct = MAX_DISTINCT_ISSUES as i64;
    let fallback_rows = connection
        .query(FALLBACK_CANDIDATES_SQL, &[&scene_ids, &max_distinct])
        .await
        .map_err(query_error)?;
    let fallback_candidates: Vec<CreatorShowcaseIssue> = fallback_rows
        .iter()
        .map(|row| CreatorShowcaseIssue {
            issue_id: row.get(0),
            thread_id: row.get(1),
            thread_title: row.get(2),
            issue_number: row.get(3),
            effective_rating: row.get(4),
            cover_url: None,
        })
        .collect();

    transaction.commit().await.map_err(query_error)?;
    Ok(ShowcaseStage {
        coverage,
        total_qualifying: total_qualifying.max(0) as usize,
        winners,
        scenes,
        fallback_candidates,
    })
}

pub async fn get_showcase(
    State(state): State<Arc<AppState>>,
    claims: crate::auth::VerifiedAccessClaims,
    headers: HeaderMap,
    query: Result<Query<CreatorShowcaseQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(query) = query.map_err(|_| super::validation_failed())?;
    let user_id = super::resolve_user_id(&state, &claims).await?;
    let timezone = reader_timezone(&headers)?;
    let (local_date, seconds_to_midnight, version) =
        local_day_clock(&state, &timezone, user_id).await?;
    // Without an explicit seed or token the exhibition is the reader's day,
    // not a fresh random order: same user + local date repeats the sequence
    // across requests and reloads (#7517).
    let cursor = order::resolve(query.seed, query.page_token.as_deref(), || {
        order::daily_seed(user_id, &local_date)
    })?;
    let etag = cache::validator(user_id, &timezone, &local_date, cursor, version);
    let response_headers = cache::headers(&etag, seconds_to_midnight)?;
    if crate::http_cache::matches_validator(&headers, &etag) {
        return Ok((StatusCode::NOT_MODIFIED, response_headers).into_response());
    }
    #[cfg(test)]
    cache::FULL_LOADS.with(|count| count.set(count.get() + 1));

    let stage = stage_showcase(&state, user_id, cursor.seed, cursor.offset).await?;
    let scenes = stage.scenes;
    let total_qualifying = stage.total_qualifying;

    // Ranked scenes do not exclude each other's issues or covers (#6862:
    // shared credits are normal). These unions only keep the mixed fallback
    // below drawing from issues and covers no ranked scene shows.
    let scene_issue_ids: std::collections::HashSet<i64> = scenes
        .iter()
        .flat_map(|scene| scene.issues.iter().map(|issue| issue.issue_id))
        .collect();
    let scene_cover_urls = scene_display_cover_urls(&scenes);
    let fallback_budget =
        MAX_FALLBACK_ISSUES.min(MAX_DISTINCT_ISSUES.saturating_sub(scene_issue_ids.len()));

    // Fallback: unranked mixed-collection scene from remaining attributed issues.
    // Excludes issues a ranked scene shows, dedupes normalized cover URLs within
    // the fallback itself and never exceeds the leftover distinct-issue budget.
    let fallback_issues: Vec<CreatorShowcaseIssue> = if fallback_budget > 0 {
        let fallback_ids: Vec<i64> = stage
            .fallback_candidates
            .iter()
            .map(|issue| issue.issue_id)
            .collect();
        let fallback_covers = load_covers(&state, user_id, &fallback_ids).await?;
        select_fallback_issues(
            stage.fallback_candidates,
            &fallback_covers,
            &scene_cover_urls,
            fallback_budget,
        )
    } else {
        Vec::new()
    };

    let next_offset = if scenes.len() >= MAX_SCENES {
        stage
            .winners
            .get(MAX_SCENES - 1)
            .map(|winner| winner.rn as usize)
            .unwrap_or(total_qualifying)
    } else {
        total_qualifying
    };
    let next_page_token = (next_offset < total_qualifying).then(|| {
        order::encode(order::Cursor {
            seed: cursor.seed,
            offset: next_offset,
        })
    });
    Ok((
        response_headers,
        Json(CreatorShowcaseResponse {
            scenes,
            fallback: CreatorShowcaseFallback {
                issues: fallback_issues,
            },
            seed: cursor.seed,
            next_page_token,
        }),
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// OpenAPI documentation-only operation
// ---------------------------------------------------------------------------

#[utoipa::path(get, path = "/api/v2/creators/showcase", tag = "creators",
    operation_id = "creators_showcase", params(CreatorShowcaseQuery),
    responses((status = 200, description = "Creator showcase", body = CreatorShowcaseResponse),
        (status = 400, description = "Invalid page_token, or a seed that does not match it"),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Validation failed")),
    security(("HTTPBearer" = [])))]
pub fn showcase_documentation() {}

// Re-exports kept for the co-located test module.
#[cfg(test)]
pub(super) use showcase_sql::fold_pairs_for_test;
