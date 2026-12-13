//! Bounded read-only creator showcase projection: `GET /api/v2/creators/showcase`.
//!
//! Returns up to four ranked creator scenes (up to eight rated issues each, at
//! most 32 distinct issues total) plus an unranked mixed-collection fallback
//! scene capped at six issues. Ranked scenes are independent exhibitions:
//! a shared issue or cover may appear in more than one creator's scene, and
//! issue/cover distinctness applies only within a single scene (#6862). The
//! fallback still draws from issues and covers not shown in any ranked scene.
//! Reuses the canonical creator aggregations in `creators_v2.rs` (headline-role
//! population, latest effective personal ratings, stable creator keys, the
//! five-rated-issue reliability threshold, coverage semantics). Never computes
//! averages from the sampled covers, makes no ComicVine calls, and does no image
//! proxying. Cover URLs come from one bounded set-based SQL query over the stored
//! provider metadata.

use crate::{
    db::{checkout, query_error},
    issue_cover, ApiError, AppState,
};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use utoipa::ToSchema;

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
    #[schema(required)]
    pub average_rating: Option<f64>,
    pub ratings_count: i64,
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
}

const MAX_SCENES: usize = 4;
const MAX_ISSUES_PER_SCENE: usize = 8;
const MAX_DISTINCT_ISSUES: usize = 32;
/// The unranked fallback keeps its original six-issue cap.
const MAX_FALLBACK_ISSUES: usize = 6;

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

/// Build the ranked creator pools from the library, mirroring the summary
/// endpoint's headline-rated average so averages and counts agree. Only
/// creators meeting the canonical five-rated-issue reliability threshold
/// (`creators_v2::MIN_RATED_FOR_RELIABLE`) are ranked: a smaller sample is
/// insufficient (the compare endpoint flags it `insufficient_data` while the
/// summary contract still reports the raw average/count), so its issues
/// surface unranked in the mixed fallback instead of a ranked scene.
fn build_pools(library: &super::CreatorLibrary) -> Vec<CreatorPool> {
    let mut pools: Vec<CreatorPool> = Vec::new();
    for creator_id in super::all_creator_ids(library) {
        let Some(attr) = super::attribution(library, creator_id) else {
            continue;
        };
        let ratings = super::creator_headline_ratings(library, creator_id, &attr.issue_ids);
        if ratings.len() < super::MIN_RATED_FOR_RELIABLE {
            continue;
        }
        let average = Some(super::round2(super::mean(&ratings)));
        let mut rated_ids: Vec<i64> = attr
            .issue_ids
            .iter()
            .copied()
            .filter(|id| {
                library.ratings.contains_key(id)
                    && library.credits.get(id).into_iter().flatten().any(|credit| {
                        credit.external_id == creator_id
                            && credit
                                .roles
                                .iter()
                                .any(|role| super::HEADLINE_ROLES.contains(&role.as_str()))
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
) -> Result<Json<CreatorShowcaseResponse>, ApiError> {
    let user_id = super::resolve_user_id(&state, &claims).await?;
    let library = super::load_library(&state, user_id, super::LibraryScope::Full, false).await?;
    let pools = build_pools(&library);

    let mut scenes: Vec<CreatorShowcaseScene> = Vec::new();
    // Union of issue IDs selected for any ranked scene. Ranked scenes do not
    // exclude each other's issues (#6862: shared credits are normal, so the
    // same highly rated issue may headline several creators); this union is
    // kept only so the mixed fallback below still draws from unshown issues.
    let mut scene_issue_ids: HashSet<i64> = HashSet::new();

    for pool in pools.iter().take(MAX_SCENES) {
        let mut scene_issues: Vec<CreatorShowcaseIssue> = Vec::new();
        // Distinctness is per scene: an issue repeats across scenes freely,
        // never twice inside one scene.
        let mut seen_in_scene: HashSet<i64> = HashSet::new();
        for issue_id in &pool.rated_issue_ids {
            if scene_issues.len() >= MAX_ISSUES_PER_SCENE {
                break;
            }
            if seen_in_scene.contains(issue_id) {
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
                cover_url: None,
            });
            seen_in_scene.insert(*issue_id);
            scene_issue_ids.insert(*issue_id);
        }
        if scene_issues.is_empty() {
            continue;
        }
        let scene = CreatorShowcaseScene {
            canonical_creator_key: pool.key.clone(),
            display_name: pool.display_name.clone(),
            average_rating: pool.average_rating,
            ratings_count: pool.ratings_count,
            coverage: super::coverage(&library),
            issues: scene_issues,
        };
        scenes.push(scene);
    }

    // Batch load covers for all selected scene issues.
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

    // Dedupe cover URLs within each scene only (#6862): a cover may appear in
    // different creators' scenes, but repeats inside one scene collapse to the
    // first issue carrying it, so traversal order across scenes can no longer
    // empty a later scene. Issues dropped here stay in `scene_issue_ids`, so
    // the fallback does not resurrect them. Track the union of retained scene
    // covers for the fallback below.
    let mut scene_cover_urls: HashSet<String> = HashSet::new();
    for scene in scenes.iter_mut() {
        let mut seen_in_scene: HashSet<String> = HashSet::new();
        scene.issues.retain(
            |issue| !matches!(&issue.cover_url, Some(url) if !seen_in_scene.insert(url.clone())),
        );
        for issue in &scene.issues {
            if let Some(url) = &issue.cover_url {
                scene_cover_urls.insert(url.clone());
            }
        }
    }
    // Within-scene cover-URL dedupe can empty a scene; drop empty scenes.
    scenes.retain(|scene| !scene.issues.is_empty());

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
