//! Bounded read-only creator showcase projection: `GET /api/v2/creators/showcase`.
//!
//! Returns up to four ranked creator scenes (up to six rated issues each, at most
//! 24 distinct issues total) plus an unranked mixed-collection fallback scene.
//! Reuses the canonical creator aggregations in `creators_v2.rs` (headline-role
//! population, latest effective personal ratings, stable creator keys, the
//! five-rated-issue reliability threshold, coverage semantics). Never computes
//! averages from the sampled covers, makes no ComicVine calls, and does no image
//! proxying. Cover URLs come from one bounded set-based SQL query over the stored
//! provider metadata.

use crate::{
    creators_v2::{
        coverage, creator_headline_ratings, attribution, load_library, resolve_user_id,
        CreatorLibrary, CreatorSummaryCoverage, HEADLINE_ROLES, MIN_RATED_FOR_RELIABLE,
    },
    db::{checkout, query_error},
    issue_cover,
    ApiError, AppState,
};
use axum::{
    extract::{State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use utoipa::{IntoParams, ToSchema};

/// A creator scene: up to six of one creator's highest-rated issues.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct CreatorShowcaseIssue {
    pub issue_id: i64,
    pub issue_number: String,
    pub thread_id: i64,
    pub thread_title: String,
    #[schema(required)]
    pub effective_rating: Option<f64>,
    pub cover_url: Option<String>,
}

/// One ranked creator scene.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct CreatorShowcaseScene {
    pub canonical_creator_key: String,
    pub display_name: String,
    #[schema(required)]
    pub average_rating: Option<f64>,
    pub ratings_count: i64,
    pub coverage: CreatorSummaryCoverage,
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
}

const MAX_SCENES: usize = 4;
const MAX_ISSUES_PER_SCENE: usize = 6;
const MAX_DISTINCT_ISSUES: usize = 24;

/// One creator's candidate pool: rated headline issue IDs sorted by rating desc.
struct CreatorPool {
    key: String,
    display_name: String,
    average_rating: Option<f64>,
    ratings_count: i64,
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
        "SELECT i.id::bigint, {cover}
         FROM issues i
         JOIN threads t ON t.id = i.thread_id
         LEFT JOIN LATERAL (
             SELECT x.metadata_json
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
    // Ensure every requested issue has an entry (None when no cover).
    for id in issue_ids {
        covers.entry(*id).or_insert(None);
    }
    Ok(covers)
}

/// Build the ranked creator pools from the library, mirroring the summary
/// endpoint's headline-rated average so averages and counts agree.
fn build_pools(library: &CreatorLibrary) -> Vec<CreatorPool> {
    let mut pools: Vec<CreatorPool> = Vec::new();
    for creator_id in crate::creators_v2::all_creator_ids(library) {
        let Some(attr) = attribution(library, creator_id) else {
            continue;
        };
        let ratings = creator_headline_ratings(library, creator_id, &attr.issue_ids);
        if ratings.is_empty() {
            continue;
        }
        let average = (!ratings.is_empty()).then(|| {
            crate::creators_v2::round2(crate::creators_v2::mean(&ratings))
        });
        let mut rated_ids: Vec<i64> = attr
            .issue_ids
            .iter()
            .copied()
            .filter(|id| {
                library.ratings.contains_key(id)
                    && library
                        .credits
                        .get(id)
                        .into_iter()
                        .flatten()
                        .any(|credit| {
                            credit.external_id == creator_id
                                && HEADLINE_ROLES.contains(&credit.roles.as_str())
                        })
            })
            .collect();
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
    // Rank by average rating desc, deterministic ties by creator key.
    pools.sort_by(|a, b| {
        b.average_rating
            .partial_cmp(&a.average_rating)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.key.cmp(&b.key))
    });
    pools
}

/// All issues attributed to any creator (for the mixed fallback), deduplicated.
fn all_attributed_issue_ids(library: &CreatorLibrary) -> Vec<i64> {
    let mut ids: BTreeSet<i64> = BTreeSet::new();
    for issue_ids in library.credits.values().flat_map(|credits| {
        credits.iter().filter_map(move |credit| {
            let _ = credit;
            None::<i64>
        })
    }) {
        let _ = ids;
    }
    // Simpler: iterate all credits, collect issue ids from the credits map keys.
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
) -> Result<Json<CreatorShowcaseResponse>, ApiError> {
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(&state, user_id, crate::creators_v2::LibraryScope::Full, false)
        .await?;
    let pools = build_pools(&library);

    let mut scenes: Vec<CreatorShowcaseScene> = Vec::new();
    let mut claimed_issues: HashSet<i64> = HashSet::new();
    let mut claimed_covers: HashSet<String> = HashSet::new();

    for pool in pools.iter().take(MAX_SCENES) {
        let mut scene_issues: Vec<CreatorShowcaseIssue> = Vec::new();
        for issue_id in &pool.rated_issue_ids {
            if scene_issues.len() >= MAX_ISSUES_PER_SCENE {
                break;
            }
            if claimed_issues.contains(issue_id) {
                continue;
            }
            let Some(issue) = library.issue(*issue_id) else {
                continue;
            };
            let rating = library.ratings.get(issue_id).copied();
            scene_issues.push(CreatorShowcaseIssue {
                issue_id: issue.id,
                issue_number: issue.issue_number.clone(),
                thread_id: issue.thread_id,
                thread_title: issue.thread_title.clone(),
                effective_rating: rating,
                cover_url: None, // filled after batch cover lookup
            });
            claimed_issues.insert(*issue_id);
        }
        if scene_issues.is_empty() {
            continue;
        }
        let scene = CreatorShowcaseScene {
            canonical_creator_key: pool.key.clone(),
            display_name: pool.display_name.clone(),
            average_rating: pool.average_rating,
            ratings_count: pool.ratings_count,
            coverage: coverage(&library),
            issues: scene_issues,
        };
        scenes.push(scene);
    }

    // Batch load covers for all selected issues.
    let selected_ids: Vec<i64> = scenes
        .iter()
        .flat_map(|scene| scene.issues.iter().map(|issue| issue.issue_id))
        .collect();
    let covers = load_covers(&state, user_id, &selected_ids).await?;
    for scene in scenes.iter_mut() {
        for issue in scene.issues.iter_mut() {
            issue.cover_url = covers.get(&issue.issue_id).cloned().flatten();
        }
    }

    // Dedupe cover URLs across scenes: a cover URL may appear once.
    let mut seen_covers: HashSet<String> = HashSet::new();
    for scene in scenes.iter_mut() {
        scene.issues.retain(|issue| {
            match &issue.cover_url {
                Some(url) if !seen_covers.insert(url.clone()) => false,
                _ => true,
            }
        });
    }

    // Fallback: unranked mixed-collection scene from remaining attributed issues.
    let mut fallback_issues: Vec<CreatorShowcaseIssue> = Vec::new();
    for issue_id in all_attributed_issue_ids(&library) {
        if fallback_issues.len() >= MAX_ISSUES_PER_SCENE {
            break;
        }
        if claimed_issues.contains(&issue_id) {
            continue;
        }
        let Some(issue) = library.issue(issue_id) else {
            continue;
        };
        let rating = library.ratings.get(&issue_id).copied();
        fallback_issues.push(CreatorShowcaseIssue {
            issue_id: issue.id,
            issue_number: issue.issue_number.clone(),
            thread_id: issue.thread_id,
            thread_title: issue.thread_title.clone(),
            effective_rating: rating,
            cover_url: None,
        });
        claimed_issues.insert(issue_id);
    }
    let fallback_ids: Vec<i64> = fallback_issues.iter().map(|i| i.issue_id).collect();
    let fallback_covers = load_covers(&state, user_id, &fallback_ids).await?;
    for issue in fallback_issues.iter_mut() {
        issue.cover_url = fallback_covers.get(&issue.issue_id).cloned().flatten();
    }

    // Bound total distinct issues across scenes + fallback.
    let mut total = scenes.iter().map(|s| s.issues.len()).sum::<usize>()
        + fallback_issues.len();
    while total > MAX_DISTINCT_ISSUES && !fallback_issues.is_empty() {
        fallback_issues.pop();
        total -= 1;
    }

    Ok(Json(CreatorShowcaseResponse {
        scenes,
        fallback: CreatorShowcaseFallback {
            issues: fallback_issues,
        },
    }))
}

// ---------------------------------------------------------------------------
// OpenAPI documentation-only operation
// ---------------------------------------------------------------------------

#[utoipa::path(get, path = "/api/v2/creators/showcase", tag = "creators",
    operation_id = "creators_showcase",
    responses((status = 200, description = "Creator showcase", body = CreatorShowcaseResponse),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub fn showcase_documentation() {}
