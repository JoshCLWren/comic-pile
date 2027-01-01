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
//! Eligibility, statistics, ranking and cover selection run as bounded
//! set-based SQL over the canonical library semantics (latest effective
//! personal ratings, identity dedupe, stable creator keys, coverage), so a
//! page transfers only its own rows instead of the full library (#8355);
//! exhibition statistics stay showcase-specific and leave the canonical
//! headline-only detail/analytics semantics untouched. Never computes
//! averages from the sampled covers, makes no ComicVine calls, and does no
//! image proxying.

use crate::{
    db::{checkout, query_error},
    ApiError, AppState,
};
use axum::{
    extract::{rejection::QueryRejection, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};
use utoipa::{IntoParams, ToSchema};

mod bounded;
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
/// Candidate creators whose covers load together in one bounded query.
const COVER_BATCH_POOLS: usize = 8;
/// Exhibition floor (#7223): a creator needs at least this many distinct
/// personally rated issues with a verified exhibiting credit before any cover
/// lookup runs.
const MIN_EXHIBITION_RATED_ISSUES: usize = 6;
/// Exhibition floor (#7223): a scene needs at least this many issues with
/// usable covers resolving to this many distinct normalized display cover
/// URLs. Provider size aliases cannot count twice.
const MIN_EXHIBITION_COVERS: usize = 6;

/// One creator's candidate pool: the qualifying rated population (#7223),
/// initialized in rating-desc order and re-ordered per exhibition seed before
/// scene selection (#7224), with its exhibition statistics.
#[derive(Debug)]
struct CreatorPool {
    key: String,
    display_name: String,
    average_rating: f64,
    ratings_count: i64,
    credited_roles: Vec<String>,
    rated_issue_ids: Vec<i64>,
}

/// Fill one creator's scene in rating order (#6864): skip issues with no
/// usable stored cover and issues whose normalized display cover URL already
/// appeared in this scene — two provider size aliases of one asset are one
/// artwork (#7223) — then keep going until the scene holds sixty-four issues or
/// the creator's qualifying population runs out. The wire keeps each issue's
/// exact stored cover URL; only distinctness is judged on the normalized
/// display value. A result shorter than [`MIN_EXHIBITION_COVERS`] means the
/// creator cannot fill the exhibition floor and the caller moves on to the
/// next candidate.
fn scene_issues(
    pool: &CreatorPool,
    library: &super::CreatorLibrary,
    covers: &HashMap<i64, Option<String>>,
) -> Vec<CreatorShowcaseIssue> {
    let mut issues: Vec<CreatorShowcaseIssue> = Vec::new();
    let mut seen_covers: HashSet<String> = HashSet::new();
    for issue_id in &pool.rated_issue_ids {
        if issues.len() >= MAX_ISSUES_PER_SCENE {
            break;
        }
        let Some(cover) = usable_cover(covers.get(issue_id).and_then(Option::as_ref)) else {
            continue;
        };
        let Some(issue) = library.issue(*issue_id) else {
            continue;
        };
        if !seen_covers.insert(display_cover_url(cover)) {
            continue;
        }
        issues.push(CreatorShowcaseIssue {
            issue_id: issue.id,
            issue_number: issue.issue_number.clone(),
            thread_id: issue.thread_id,
            thread_title: issue.thread_title.clone(),
            effective_rating: library.ratings.get(issue_id).copied(),
            cover_url: Some(cover.to_owned()),
        });
    }
    issues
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
    // Bounded set-based reads (#8355): eligible creator ids first, then
    // per-batch statistics and cover-deduped scene candidates, all in one
    // read transaction with JIT off (the unnamed-statement recompile the
    // old full-library loader disabled for, #8294). The full library never
    // crosses the wire; the seeded shuffle and page offset slicing happen
    // over the compact eligible-id list.
    let mut connection = checkout(&state).await?;
    let transaction = connection.transaction().await.map_err(query_error)?;
    transaction
        .batch_execute("SET LOCAL jit = off")
        .await
        .map_err(query_error)?;
    let connection = &*transaction;
    let mut eligible = bounded::eligible_creator_ids(connection, user_id).await?;
    eligible.sort_by_cached_key(|creator_id| {
        let key = format!("creator:{creator_id}");
        (order::shuffle_key(cursor.seed, &key), key)
    });
    let start = cursor.offset.min(eligible.len());
    let mut next_offset = start;

    // Fill ranked scenes creator by creator (#6864). Statistics and scene
    // candidates load in set-based queries per batch of candidate creators,
    // so the next eligible creator can take a slot when an earlier one has
    // no usable art, and the usual case of two well-covered creators costs
    // one batch.
    let mut scenes: Vec<CreatorShowcaseScene> = Vec::new();
    let mut coverage: Option<super::CreatorSummaryCoverage> = None;
    for batch in eligible[start..].chunks(COVER_BATCH_POOLS) {
        if scenes.len() >= MAX_SCENES {
            break;
        }
        let stats = bounded::creator_stats(connection, user_id, batch).await?;
        let candidates =
            bounded::scene_candidates(connection, user_id, batch, cursor.seed).await?;
        let mut by_creator: HashMap<i64, Vec<bounded::SceneCandidate>> = HashMap::new();
        let mut batch_issues: BTreeMap<i64, super::OwnedIssue> = BTreeMap::new();
        let mut ratings: HashMap<i64, f64> = HashMap::new();
        let mut covers: HashMap<i64, Option<String>> = HashMap::new();
        for candidate in candidates {
            ratings.insert(candidate.issue_id, candidate.rating);
            covers.insert(candidate.issue_id, Some(candidate.cover_url.clone()));
            batch_issues
                .entry(candidate.issue_id)
                .or_insert_with(|| super::OwnedIssue {
                    id: candidate.issue_id,
                    status: "read".to_string(),
                    thread_id: candidate.thread_id,
                    thread_title: candidate.thread_title.clone(),
                    issue_number: candidate.issue_number.clone(),
                    queue_position: 0,
                    position: 0,
                });
            by_creator
                .entry(candidate.creator_id)
                .or_default()
                .push(candidate);
        }
        let batch_issue_vec: Vec<super::OwnedIssue> = batch_issues.into_values().collect();
        let issue_index: HashMap<i64, usize> = batch_issue_vec
            .iter()
            .enumerate()
            .map(|(index, issue)| (issue.id, index))
            .collect();
        let library = super::CreatorLibrary {
            issues: batch_issue_vec,
            issue_index,
            credits: HashMap::new(),
            ratings,
            rating_timestamps: HashMap::new(),
            metadata_issues: HashSet::new(),
            missing_rating_causes: HashMap::new(),
            coverage_override: None,
        };
        for creator_id in batch {
            if scenes.len() >= MAX_SCENES {
                break;
            }
            next_offset += 1;
            let Some(stat) = stats.get(creator_id) else {
                continue;
            };
            let mut credited_roles = stat.credited_roles.clone();
            credited_roles.sort();
            credited_roles.dedup();
            let mut pool = CreatorPool {
                key: format!("creator:{creator_id}"),
                display_name: stat.display_name.clone(),
                average_rating: super::round2(stat.rating_sum / stat.ratings_count.max(1) as f64),
                ratings_count: stat.ratings_count,
                credited_roles,
                rated_issue_ids: by_creator
                    .get(creator_id)
                    .map(|rows| rows.iter().map(|row| row.issue_id).collect())
                    .unwrap_or_default(),
            };
            order::order_pool_issues(
                std::slice::from_mut(&mut pool),
                &library.ratings,
                cursor.seed,
            );
            let issues = scene_issues(&pool, &library, &covers);
            // The displayed-art floor (#7223): six issues with usable covers
            // resolving to six distinct normalized display URLs. A thinner
            // scene never exhibits; the traversal continues past this creator
            // to the next candidate instead of stopping at a thin scene.
            if issues.len() < MIN_EXHIBITION_COVERS {
                continue;
            }
            if coverage.is_none() {
                coverage = Some(
                    super::creators_v2_identity::load_coverage(connection, user_id).await?,
                );
            }
            let Some(scene_coverage) = coverage.clone() else {
                continue;
            };
            scenes.push(CreatorShowcaseScene {
                canonical_creator_key: pool.key.clone(),
                display_name: pool.display_name.clone(),
                average_rating: Some(pool.average_rating),
                ratings_count: pool.ratings_count,
                credited_roles: pool.credited_roles.clone(),
                coverage: scene_coverage,
                issues,
            });
        }
    }

    // Ranked scenes do not exclude each other's issues or covers (#6862:
    // shared credits are normal). These unions only keep the mixed fallback
    // below drawing from issues and covers no ranked scene shows.
    let scene_issue_ids: HashSet<i64> = scenes
        .iter()
        .flat_map(|scene| scene.issues.iter().map(|issue| issue.issue_id))
        .collect();
    let scene_cover_urls: HashSet<String> = scene_display_cover_urls(&scenes);
    let fallback_budget =
        MAX_FALLBACK_ISSUES.min(MAX_DISTINCT_ISSUES.saturating_sub(scene_issue_ids.len()));

    // Fallback: unranked mixed-collection scene from remaining attributed
    // issues, windowed in SQL to the same bounded candidate count the
    // in-Rust selection always considered, then exclusion/dedupe by
    // normalized display URL. It may only use leftover distinct-issue budget.
    let fallback_issues: Vec<CreatorShowcaseIssue> = if fallback_budget > 0 {
        let scene_ids: Vec<i64> = scene_issue_ids.iter().copied().collect();
        let rows = bounded::fallback_candidates(connection, user_id, &scene_ids).await?;
        let mut fallback_covers: HashMap<i64, Option<String>> = HashMap::new();
        let fallback_candidates: Vec<CreatorShowcaseIssue> = rows
            .iter()
            .map(|row| {
                fallback_covers.insert(row.issue_id, row.cover_url.clone());
                CreatorShowcaseIssue {
                    issue_id: row.issue_id,
                    issue_number: row.issue_number.clone(),
                    thread_id: row.thread_id,
                    thread_title: row.thread_title.clone(),
                    effective_rating: row.rating,
                    cover_url: None,
                }
            })
            .collect();
        select_fallback_issues(
            fallback_candidates,
            &fallback_covers,
            &scene_cover_urls,
            fallback_budget,
        )
    } else {
        Vec::new()
    };
    transaction.commit().await.map_err(query_error)?;

    let next_page_token = (next_offset < eligible.len()).then(|| {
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
