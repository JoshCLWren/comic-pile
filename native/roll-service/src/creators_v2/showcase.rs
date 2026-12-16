//! Bounded read-only creator showcase projection: `GET /api/v2/creators/showcase`.
//!
//! Returns up to four creator scenes (up to eight rated issues each, at most
//! 32 distinct issues total) plus an unranked mixed-collection fallback scene
//! capped at six issues. Creators come in a seed-stable shuffled order, four
//! scenes a page: `seed` repeats an order and `next_page_token` walks it until
//! every creator with usable art has exhibited once (#6867). Scenes are
//! independent exhibitions:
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
//! Reuses the canonical creator library in `creators_v2.rs` (latest effective
//! personal ratings, identity dedupe, stable creator keys, coverage
//! semantics); exhibition statistics are showcase-specific and leave the
//! canonical headline-only detail/analytics semantics untouched. Never
//! computes averages from the sampled covers, makes no ComicVine calls, and
//! does no image proxying. Cover URLs come from bounded set-based SQL queries
//! over the stored provider metadata, one per batch of candidate creators.

use crate::{
    db::{checkout, query_error},
    issue_cover, ApiError, AppState,
};
use axum::{
    extract::{rejection::QueryRejection, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use utoipa::{IntoParams, ToSchema};

mod order;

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

const MAX_SCENES: usize = 4;
const MAX_ISSUES_PER_SCENE: usize = 8;
const MAX_DISTINCT_ISSUES: usize = 32;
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
/// sorted by rating desc then issue id asc, with its exhibition statistics.
struct CreatorPool {
    key: String,
    display_name: String,
    average_rating: f64,
    ratings_count: i64,
    credited_roles: Vec<String>,
    rated_issue_ids: Vec<i64>,
}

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
    let cover = issue_cover::cover_sql("x.metadata_json");
    let sql = format!(
        "SELECT i.id::bigint, mapping.cover_url
         FROM issues i
         JOIN threads t ON t.id = i.thread_id
         LEFT JOIN LATERAL (
             SELECT {cover} AS cover_url
             FROM issue_external_identity_mappings m
             JOIN external_identities x ON x.id = m.external_identity_id
             WHERE m.issue_id = i.id
               AND x.entity_type = 'issue'
               AND m.status = 'confirmed'
               AND lower(x.provider) IN ('comicvine', 'comic_vine')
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

/// A stored cover is usable when it is a non-blank URL.
fn usable_cover(url: Option<&String>) -> Option<&str> {
    url.map(|url| url.trim()).filter(|url| !url.is_empty())
}

/// The Comic Vine host whose uploads serve one asset under several size
/// segments (#7223).
const COMICVINE_COVER_HOST: &str = "comicvine.gamespot.com";
/// Path segments naming one rendition of the same asset, mirroring the
/// frontend `RESIZABLE_SEGMENTS` in `utils/coverImageSource.ts`. Avatar crops
/// (`square_avatar`, `square_small`) are deliberately not resizable covers.
const RESIZABLE_COVER_SEGMENTS: [&str; 4] = [
    "original",
    "scale_large",
    "scale_medium",
    "scale_small",
];
/// The rendition every compact cover surface displays (#7223).
const DISPLAY_COVER_SEGMENT: &str = "scale_small";

/// The normalized display URL of one stored cover (#7223): Comic Vine
/// gamespot uploads serve the same asset under `original`, `scale_large`,
/// `scale_medium` and `scale_small` segments, and every one of them displays
/// as `scale_small` — the URL `coverUrlForDisplay(url, 'compact')` renders,
/// exactly what the ambient cover pool normalizes before its own dedupe.
/// Two size aliases of one asset therefore normalize to one value and cannot
/// count as two distinct covers. Every other URL (other providers, crops,
/// query strings, fragments) keeps its exact stored value; this never invents
/// a transform for a source it does not control.
fn display_cover_url(url: &str) -> String {
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .or_else(|| {
            let (scheme, rest) = url.split_once("://")?;
            scheme.eq_ignore_ascii_case("http").then_some(rest)
        })
    else {
        return url.to_owned();
    };
    let host_end = rest
        .find(['/', '?', '#'])
        .unwrap_or(rest.len());
    if !rest[..host_end].eq_ignore_ascii_case(COMICVINE_COVER_HOST) {
        return url.to_owned();
    }
    let path_and_tail = &rest[host_end..];
    let tail_start = path_and_tail
        .find(['?', '#'])
        .unwrap_or(path_and_tail.len());
    let (path, tail) = path_and_tail.split_at(tail_start);
    let segments: Vec<&str> = path.split('/').collect();
    let Some(uploads_at) = segments.iter().position(|segment| *segment == "uploads") else {
        return url.to_owned();
    };
    let Some(variant_at) = segments[uploads_at + 1..]
        .iter()
        .position(|segment| RESIZABLE_COVER_SEGMENTS.contains(segment))
        .map(|offset| uploads_at + 1 + offset)
    else {
        return url.to_owned();
    };
    if segments[variant_at] == DISPLAY_COVER_SEGMENT {
        return url.to_owned();
    }
    let mut normalized = String::with_capacity(url.len());
    normalized.push_str(&url[..host_end + 7 + 1 + 1]); // never reached; replaced below
    let _ = &mut normalized;
    // Rebuild the URL byte-exactly outside the rewritten segment.
    let prefix_len = url.len() - path_and_tail.len() + path.len();
    normalized.clear();
    normalized.push_str(&url[..prefix_len]);
    for (index, segment) in segments.iter().enumerate() {
        if index > 0 {
            normalized.push('/');
        }
        if index == variant_at {
            normalized.push_str(DISPLAY_COVER_SEGMENT);
        } else {
            normalized.push_str(segment);
        }
    }
    normalized.push_str(tail);
    normalized
}

/// Fill one creator's scene in rating order (#6864): skip issues with no
/// usable stored cover and issues repeating an issue ID or cover URL already
/// in this scene, then keep going until the scene holds eight issues or the
/// creator's rated issues run out. An empty result means the creator has no
/// usable art and the caller moves on to the next candidate.
fn scene_issues(
    pool: &CreatorPool,
    library: &super::CreatorLibrary,
    covers: &HashMap<i64, Option<String>>,
) -> Vec<CreatorShowcaseIssue> {
    let mut issues: Vec<CreatorShowcaseIssue> = Vec::new();
    let mut seen_ids: HashSet<i64> = HashSet::new();
    let mut seen_covers: HashSet<&str> = HashSet::new();
    for issue_id in &pool.rated_issue_ids {
        if issues.len() >= MAX_ISSUES_PER_SCENE {
            break;
        }
        let Some(cover) = usable_cover(covers.get(issue_id).and_then(Option::as_ref)) else {
            continue;
        };
        if seen_ids.contains(issue_id) || seen_covers.contains(cover) {
            continue;
        }
        let Some(issue) = library.issue(*issue_id) else {
            continue;
        };
        seen_ids.insert(*issue_id);
        seen_covers.insert(cover);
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

/// Credit roles that make a rated issue part of a creator's exhibition: the
/// canonical headline roles plus cover artists (#6866). Only the headline
/// roles count toward the creator's average and rating count.
fn exhibits_issue(role: &str) -> bool {
    role == "cover" || super::HEADLINE_ROLES.contains(&role)
}

/// Build the creator pools from the library (#6866). Any creator credited,
/// as a headline creator or cover artist, on at least one rated issue may
/// exhibit; the cover backfill then skips creators with no usable art.
/// Statistics stay canonical: `ratings_count` is the summary endpoint's
/// headline-rated count, and `average_rating` is its headline average only
/// once that count meets the five-rated-issue reliability threshold
/// (`creators_v2::MIN_RATED_FOR_RELIABLE`). A smaller sample, including a
/// cover-only creator with no headline ratings, shows a null average, so a
/// thin sample never reads as a reliable score.
fn build_pools(library: &super::CreatorLibrary) -> Vec<CreatorPool> {
    let mut pools: Vec<CreatorPool> = Vec::new();
    for creator_id in super::all_creator_ids(library) {
        let Some(attr) = super::attribution(library, creator_id) else {
            continue;
        };
        let ratings = super::creator_headline_ratings(library, creator_id, &attr.issue_ids);
        let average = (ratings.len() >= super::MIN_RATED_FOR_RELIABLE)
            .then(|| super::round2(super::mean(&ratings)));
        let mut rated_ids: Vec<i64> = attr
            .issue_ids
            .iter()
            .copied()
            .filter(|id| {
                library.ratings.contains_key(id)
                    && library.credits.get(id).into_iter().flatten().any(|credit| {
                        credit.external_id == creator_id
                            && credit.roles.iter().any(|role| exhibits_issue(role))
                    })
            })
            .collect();
        if rated_ids.is_empty() {
            continue;
        }
        rated_ids.sort_by(|a, b| {
            library
                .ratings
                .get(b)
                .copied()
                .partial_cmp(&library.ratings.get(a).copied())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(b))
        });
        pools.push(CreatorPool {
            key: format!("creator:{creator_id}"),
            display_name: attr.display_name.clone(),
            average_rating: average,
            ratings_count: ratings.len() as i64,
            rated_issue_ids: rated_ids,
        });
    }
    pools
}

/// Order the pools for one seed (#6867): a stable hash of seed and creator
/// key, ties broken by key, so one seed always walks creators the same way.
fn shuffle_pools(pools: &mut [CreatorPool], seed: u32) {
    pools.sort_by_cached_key(|pool| (order::shuffle_key(seed, &pool.key), pool.key.clone()));
}

/// All issue IDs attributed to any creator (for the mixed fallback), deduplicated.
fn all_attributed_issue_ids(library: &super::CreatorLibrary) -> Vec<i64> {
    let mut ids: BTreeSet<i64> = BTreeSet::new();
    for issue_id in library.credits.keys() {
        ids.insert(*issue_id);
    }
    let mut v: Vec<i64> = ids.into_iter().collect();
    v.sort();
    v
}

pub async fn get_showcase(
    State(state): State<Arc<AppState>>,
    claims: crate::auth::VerifiedAccessClaims,
    query: Result<Query<CreatorShowcaseQuery>, QueryRejection>,
) -> Result<Json<CreatorShowcaseResponse>, ApiError> {
    let Query(query) = query.map_err(|_| super::validation_failed())?;
    let cursor = order::resolve(query.seed, query.page_token.as_deref(), rand::random::<u32>)?;
    let user_id = super::resolve_user_id(&state, &claims).await?;
    let library = super::load_library(&state, user_id, super::LibraryScope::Full, false).await?;
    let mut pools = build_pools(&library);
    shuffle_pools(&mut pools, cursor.seed);
    let start = cursor.offset.min(pools.len());
    let mut next_offset = start;

    // Fill ranked scenes creator by creator (#6864). Covers load in one
    // set-based query per batch of candidate creators, so the next eligible
    // creator can take a slot when an earlier one has no usable art, and the
    // usual case of four well-covered creators costs one query.
    let mut covers: HashMap<i64, Option<String>> = HashMap::new();
    let mut scenes: Vec<CreatorShowcaseScene> = Vec::new();
    for batch in pools[start..].chunks(COVER_BATCH_POOLS) {
        if scenes.len() >= MAX_SCENES {
            break;
        }
        let missing: Vec<i64> = batch
            .iter()
            .flat_map(|pool| pool.rated_issue_ids.iter().copied())
            .filter(|id| !covers.contains_key(id))
            .collect::<BTreeSet<i64>>()
            .into_iter()
            .collect();
        covers.extend(load_covers(&state, user_id, &missing).await?);
        for pool in batch {
            if scenes.len() >= MAX_SCENES {
                break;
            }
            next_offset += 1;
            let issues = scene_issues(pool, &library, &covers);
            if issues.is_empty() {
                continue;
            }
            scenes.push(CreatorShowcaseScene {
                canonical_creator_key: pool.key.clone(),
                display_name: pool.display_name.clone(),
                average_rating: pool.average_rating,
                ratings_count: pool.ratings_count,
                coverage: super::coverage(&library),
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
    let scene_cover_urls: HashSet<String> = scenes
        .iter()
        .flat_map(|scene| {
            scene
                .issues
                .iter()
                .filter_map(|issue| issue.cover_url.clone())
        })
        .collect();

    // Fallback: unranked mixed-collection scene from remaining attributed issues.
    // Collect a bounded candidate pool, load covers in one query, then filter
    // out issues/covers already shown in a ranked scene and dedupe cover URLs
    // within the fallback itself.
    let mut fallback_candidates: Vec<CreatorShowcaseIssue> = Vec::new();
    for issue_id in all_attributed_issue_ids(&library) {
        if fallback_candidates.len() >= MAX_DISTINCT_ISSUES {
            break;
        }
        if scene_issue_ids.contains(&issue_id) {
            continue;
        }
        let Some(issue) = library.issue(issue_id) else {
            continue;
        };
        let rating = library.ratings.get(&issue_id).copied();
        fallback_candidates.push(CreatorShowcaseIssue {
            issue_id: issue.id,
            issue_number: issue.issue_number.clone(),
            thread_id: issue.thread_id,
            thread_title: issue.thread_title.clone(),
            effective_rating: rating,
            cover_url: None,
        });
    }
    let fallback_ids: Vec<i64> = fallback_candidates.iter().map(|i| i.issue_id).collect();
    let fallback_covers = load_covers(&state, user_id, &fallback_ids).await?;
    let mut fallback_issues: Vec<CreatorShowcaseIssue> = Vec::new();
    let mut fallback_cover_urls: HashSet<String> = HashSet::new();
    for mut issue in fallback_candidates {
        if fallback_issues.len() >= MAX_FALLBACK_ISSUES {
            break;
        }
        issue.cover_url = fallback_covers.get(&issue.issue_id).cloned().flatten();
        if let Some(url) = &issue.cover_url {
            if scene_cover_urls.contains(url) || !fallback_cover_urls.insert(url.clone()) {
                continue;
            }
        }
        fallback_issues.push(issue);
    }

    // Bound total distinct issues across scenes + fallback. A shared issue
    // shown by several ranked scenes counts once; fallback issues are
    // disjoint from scene issues by construction above.
    let scene_distinct: HashSet<i64> = scenes
        .iter()
        .flat_map(|scene| scene.issues.iter().map(|issue| issue.issue_id))
        .collect();
    let mut total = scene_distinct.len() + fallback_issues.len();
    while total > MAX_DISTINCT_ISSUES && !fallback_issues.is_empty() {
        fallback_issues.pop();
        total -= 1;
    }

    let next_page_token = (next_offset < pools.len()).then(|| {
        order::encode(order::Cursor {
            seed: cursor.seed,
            offset: next_offset,
        })
    });
    Ok(Json(CreatorShowcaseResponse {
        scenes,
        fallback: CreatorShowcaseFallback {
            issues: fallback_issues,
        },
        seed: cursor.seed,
        next_page_token,
    }))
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
