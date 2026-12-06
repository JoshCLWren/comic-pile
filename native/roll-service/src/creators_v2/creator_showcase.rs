//! Ambient creator cover showcase for idle, sparse surfaces (issue #6267).
//!
//! `GET /api/v2/creatorShowcases` is a **reader-owned, read-only projection**.
//! It never tracks anything, never calls Comic Vine and never serves another
//! reader's comics. Creator identity, headline-role rating population, average
//! and rated-sample count all come from the canonical aggregations in
//! [`crate::creators_v2`]; this module only composes a bounded set of scenes and
//! attaches the single canonical provider cover URL per issue.
//!
//! Four scenes of at most six covers are returned. Every scene is stable for
//! the lifetime of the cached response; rotation is a browser concern. All
//! identifiers are deduplicated, so one comic never appears twice in the
//! exhibition even when duplicate threads hold the same confirmed issue.

#![forbid(unsafe_code)]

use crate::{
    auth::VerifiedAccessClaims,
    creators_v2::{self, LibraryScope},
    db::{checkout, query_error},
    ApiError, AppState,
};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
};
use utoipa::ToSchema;

/// Maximum number of rotating scenes in one response.
const SCENE_LIMIT: usize = 4;
/// Maximum covers illustrated in one scene (`4 * 6 = 24` distinct issues).
const COVERS_PER_SCENE: usize = 6;
/// Existing creator-analytics reliability threshold (#4836).
const MIN_RELIABLE_SAMPLE: i64 = 5;

/// One illustrated comic in an ambient scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ShowcaseIssue {
    /// Canonical owned issue id; safe to use with the shared exact-issue action.
    pub issue_id: i64,
    /// Id of the reader-owned series that holds this issue.
    pub thread_id: i64,
    /// Human-readable series title for the illustrated comic.
    pub series_title: String,
    /// Issue number as stored in the reader's library.
    pub issue_number: String,
    /// Exact stored provider CDN URL; the browser chooses the display variant.
    pub cover_image_url: String,
    /// Latest effective personal rating, present only in creator scenes.
    #[schema(required)]
    pub rating: Option<f64>,
}

/// Whether a scene is a creator feature or an unranked mixed collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShowcaseSceneKind {
    Creator,
    Collection,
}

/// One rotating creator feature or mixed collection scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ShowcaseScene {
    pub kind: ShowcaseSceneKind,
    /// Stable creator key (`creator:<id>`), absent for a collection scene.
    #[schema(required)]
    pub creator_key: Option<String>,
    /// Display name from verified canonical creator credits.
    #[schema(required)]
    pub creator_name: Option<String>,
    /// Whole-population personal mean, never a mean of the illustrated covers.
    #[schema(required)]
    pub average_rating: Option<f64>,
    /// Rated issues behind the mean, not the number of illustrated covers.
    #[schema(required)]
    pub rated_sample_count: Option<i64>,
    /// True when the creator has fewer than five rated issues (#6267).
    pub sample_is_partial: bool,
    /// Rated issues sorted by personal rating, highest first.
    pub issues: Vec<ShowcaseIssue>,
}

/// Bounded, stable exhibition payload for one signed-in reader.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ShowcaseResponse {
    pub scenes: Vec<ShowcaseScene>,
    /// Honest note when creator metadata does not cover the whole library.
    #[schema(required)]
    pub coverage_note: Option<String>,
}

#[derive(Debug, Clone)]
struct IssueIdentity {
    id: i64,
    thread_id: i64,
    series_title: String,
    issue_number: String,
}

#[derive(Debug, Clone)]
struct IssueCandidate {
    identity: IssueIdentity,
    rating: f64,
}

#[derive(Debug, Clone)]
struct CreatorCandidate {
    key: String,
    name: String,
    average_rating: Option<f64>,
    rated_sample_count: i64,
    issues: Vec<IssueCandidate>,
}

/// Highest personal rating first; canonical issue id is the deterministic tie breaker.
fn rank_issues(issues: &mut [IssueCandidate]) {
    issues.sort_by(|a, b| {
        b.rating
            .total_cmp(&a.rating)
            .then(a.identity.id.cmp(&b.identity.id))
    });
}

/// One set-based cover read for the small, already-deduplicated issue set.
async fn resolve_covers(
    state: &AppState,
    user_id: i32,
    issue_ids: &BTreeSet<i64>,
) -> Result<std::collections::HashMap<i64, String>, ApiError> {
    if issue_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let cover_expr = crate::issue_cover::cover_sql("ei.metadata_json");
    let sql = format!(
        "SELECT i.id::bigint, cov.cover_url
           FROM issues i
           JOIN threads t ON t.id = i.thread_id
           LEFT JOIN LATERAL (
             SELECT {cover_expr} AS cover_url
               FROM issue_external_identity_mappings m
               JOIN external_identities ei ON ei.id = m.external_identity_id
                    AND ei.entity_type = 'issue'
                    AND lower(ei.provider) IN ('comicvine', 'comic_vine')
              WHERE m.issue_id = i.id AND m.status = 'confirmed'
              ORDER BY m.confidence DESC NULLS LAST, m.updated_at DESC, m.id DESC
              LIMIT 1
           ) cov ON true
          WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
                AND i.id = ANY($2::bigint[])"
    );
    let ids: Vec<i64> = issue_ids.iter().copied().collect();
    let connection = checkout(state).await?;
    let rows = connection
        .query(&sql, &[&user_id, &ids])
        .await
        .map_err(query_error)?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let cover = row.try_get::<_, Option<String>>(1).ok().flatten()?;
            if cover.trim().is_empty() {
                return None;
            }
            Some((row.get::<_, i64>(0), cover))
        })
        .collect())
}

/// Canonical creator scenes plus a varied unranked collection fallback.
fn build_scenes(
    candidates: Vec<CreatorCandidate>,
    mixed: Vec<IssueIdentity>,
    covers: &std::collections::HashMap<i64, String>,
) -> Vec<ShowcaseScene> {
    let mut used_issues = HashSet::new();
    let mut used_covers = HashSet::new();
    let mut scenes = Vec::with_capacity(SCENE_LIMIT);

    for candidate in candidates {
        if scenes.len() >= SCENE_LIMIT.saturating_sub(1) {
            break;
        }
        let mut issues = Vec::with_capacity(COVERS_PER_SCENE);
        for issue in candidate.issues {
            let cover = match covers.get(&issue.identity.id) {
                Some(cover) => cover,
                None => continue,
            };
            if !used_issues.insert(issue.identity.id) || !used_covers.insert(cover.clone()) {
                continue;
            }
            issues.push(ShowcaseIssue {
                issue_id: issue.identity.id,
                thread_id: issue.identity.thread_id,
                series_title: issue.identity.series_title,
                issue_number: issue.identity.issue_number,
                cover_image_url: cover.clone(),
                rating: Some(issue.rating),
            });
            if issues.len() >= COVERS_PER_SCENE {
                break;
            }
        }
        if issues.is_empty() {
            continue;
        }
        scenes.push(ShowcaseScene {
            kind: ShowcaseSceneKind::Creator,
            creator_key: Some(candidate.key),
            creator_name: Some(candidate.name),
            average_rating: candidate.average_rating,
            rated_sample_count: Some(candidate.rated_sample_count),
            sample_is_partial: candidate.rated_sample_count < MIN_RELIABLE_SAMPLE,
            issues,
        });
    }

    // A final unranked scene keeps small libraries lively without inventing a
    // creator rating. It is omitted once every cover is already illustrated.
    let mut collection = Vec::with_capacity(COVERS_PER_SCENE);
    for identity in mixed {
        let cover = match covers.get(&identity.id) {
            Some(cover) => cover,
            None => continue,
        };
        if !used_issues.insert(identity.id) || !used_covers.insert(cover.clone()) {
            continue;
        }
        collection.push(ShowcaseIssue {
            issue_id: identity.id,
            thread_id: identity.thread_id,
            series_title: identity.series_title,
            issue_number: identity.issue_number,
            cover_image_url: cover.clone(),
            rating: None,
        });
        if collection.len() >= COVERS_PER_SCENE {
            break;
        }
    }
    if !collection.is_empty() && scenes.len() < SCENE_LIMIT {
        scenes.push(ShowcaseScene {
            kind: ShowcaseSceneKind::Collection,
            creator_key: None,
            creator_name: None,
            average_rating: None,
            rated_sample_count: None,
            sample_is_partial: false,
            issues: collection,
        });
    }
    scenes
}

/// `GET /api/v2/creatorShowcases` handler.
pub async fn creator_showcase(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
) -> Result<Json<ShowcaseResponse>, ApiError> {
    let user_id = creators_v2::resolve_user_id(&state, &claims).await?;
    // One canonical library load; the creator endpoints use exactly this path,
    // including reconciliation dedupe and latest effective personal ratings.
    let library = creators_v2::load_library(&state, user_id, LibraryScope::Full, false).await?;
    let mut candidates = Vec::new();
    for creator_id in creators_v2::all_creator_ids(&library) {
        let Some(owner) = creators_v2::attribution(&library, creator_id) else {
            continue;
        };
        let key = format!("creator:{creator_id}");
        let summary = creators_v2::summary_item(&library, creator_id, &key, &owner);
        if summary.ratings_count <= 0 {
            continue;
        }
        let mut issues: Vec<IssueCandidate> = owner
            .issue_ids
            .iter()
            .filter_map(|id| {
                let rating = *library.ratings.get(id)?;
                let credited = library.credits.get(id)?.iter().any(|credit| {
                    credit.external_id == creator_id && creators_v2::has_headline_role(credit)
                });
                if !credited {
                    return None;
                }
                let issue = library.issue(*id)?;
                Some(IssueCandidate {
                    identity: IssueIdentity {
                        id: *id,
                        thread_id: issue.thread_id,
                        series_title: issue.thread_title.clone(),
                        issue_number: issue.issue_number.clone(),
                    },
                    rating,
                })
            })
            .collect();
        rank_issues(&mut issues);
        issues.truncate(COVERS_PER_SCENE);
        candidates.push(CreatorCandidate {
            key,
            name: summary.display_name,
            average_rating: summary.average_rating,
            rated_sample_count: summary.ratings_count,
            issues,
        });
    }
    // Reliable samples first, then quality, strength, name and stable key.
    candidates.sort_by(|a, b| {
        let a_reliable = a.rated_sample_count >= MIN_RELIABLE_SAMPLE;
        let b_reliable = b.rated_sample_count >= MIN_RELIABLE_SAMPLE;
        b_reliable
            .cmp(&a_reliable)
            .then_with(|| {
                b.average_rating
                    .unwrap_or(f64::MIN)
                    .total_cmp(&a.average_rating.unwrap_or(f64::MIN))
            })
            .then_with(|| b.rated_sample_count.cmp(&a.rated_sample_count))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.key.cmp(&b.key))
    });
    // Reserve the fourth slot for the unranked collection, so the cover read
    // never resolves more than 24 distinct issues.
    candidates.truncate(SCENE_LIMIT.saturating_sub(1));

    // Prefer distinct series for the unranked scene, then stable ids.
    let mut seen_series = HashSet::new();
    let mut mixed: Vec<IssueIdentity> = library
        .issues
        .iter()
        .filter(|issue| seen_series.insert(issue.thread_id))
        .map(|issue| IssueIdentity {
            id: issue.id,
            thread_id: issue.thread_id,
            series_title: issue.thread_title.clone(),
            issue_number: issue.issue_number.clone(),
        })
        .collect();
    mixed.sort_by_key(|issue| issue.id);
    mixed.truncate(COVERS_PER_SCENE);

    let mut wanted: BTreeSet<i64> = mixed.iter().map(|issue| issue.id).collect();
    for candidate in &candidates {
        wanted.extend(candidate.issues.iter().map(|issue| issue.identity.id));
    }
    let covers = resolve_covers(&state, user_id, &wanted).await?;
    let scenes = build_scenes(candidates, mixed, &covers);
    let coverage = creators_v2::coverage(&library);
    let coverage_note = if coverage.ratings_complete && coverage.upcoming_complete {
        None
    } else {
        Some(
            "Some comics still lack verified creator metadata, so creator averages include only credited issues and may not cover the whole library."
                .to_string(),
        )
    };
    Ok(Json(ShowcaseResponse {
        scenes,
        coverage_note,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v2/creatorShowcases",
    responses(
        (status = 200, description = "Bounded reader-owned ambient cover scenes", body = ShowcaseResponse),
        (status = 401, description = "Not authenticated")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn showcase_documentation() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(
        id: i64,
        rating: f64,
        cover: &str,
    ) -> (CreatorCandidate, std::collections::HashMap<i64, String>) {
        (
            CreatorCandidate {
                key: format!("creator:{id}"),
                name: format!("Creator {id}"),
                average_rating: Some(rating),
                rated_sample_count: 1,
                issues: vec![IssueCandidate {
                    identity: IssueIdentity {
                        id,
                        thread_id: id,
                        series_title: format!("Series {id}"),
                        issue_number: "1".to_string(),
                    },
                    rating,
                }],
            },
            std::collections::HashMap::from([(id, cover.to_string())]),
        )
    }

    fn identity(id: i64) -> IssueIdentity {
        IssueIdentity {
            id,
            thread_id: id,
            series_title: format!("Series {id}"),
            issue_number: "1".to_string(),
        }
    }

    #[test]
    fn scenes_deduplicate_issues_and_covers() {
        let mut covers = std::collections::HashMap::new();
        let mut candidates = Vec::new();
        for (created, cover) in [
            candidate(1, 5.0, "https://cdn.test/a.jpg"),
            candidate(2, 4.0, "https://cdn.test/b.jpg"),
        ] {
            covers.extend(cover);
            candidates.push(created);
        }
        // A repeated cover must not produce a second illustration.
        covers.insert(3, "https://cdn.test/a.jpg".to_string());
        let scenes = build_scenes(
            candidates,
            vec![identity(1), identity(2), identity(3)],
            &covers,
        );
        let illustrated: Vec<i64> = scenes
            .iter()
            .flat_map(|scene| scene.issues.iter().map(|issue| issue.issue_id))
            .collect();
        assert_eq!(illustrated, vec![1, 2]);
        assert!(scenes
            .iter()
            .all(|scene| scene.kind == ShowcaseSceneKind::Creator));
        assert!(scenes.iter().all(|scene| scene.issues[0].rating.is_some()));
    }

    #[test]
    fn ranked_issues_break_ties_by_issue_id() {
        let mut issues = vec![
            IssueCandidate {
                identity: identity(9),
                rating: 4.0,
            },
            IssueCandidate {
                identity: identity(3),
                rating: 5.0,
            },
            IssueCandidate {
                identity: identity(7),
                rating: 4.0,
            },
        ];
        rank_issues(&mut issues);
        let ids: Vec<i64> = issues.iter().map(|issue| issue.identity.id).collect();
        assert_eq!(ids, vec![3, 7, 9]);
    }

    #[test]
    fn collection_scene_has_no_fabricated_rating() {
        let covers = std::collections::HashMap::from([(7, "https://cdn.test/7.jpg".to_string())]);
        let scenes = build_scenes(Vec::new(), vec![identity(7)], &covers);
        assert_eq!(scenes.len(), 1);
        assert_eq!(scenes[0].kind, ShowcaseSceneKind::Collection);
        assert_eq!(scenes[0].average_rating, None);
        assert_eq!(scenes[0].rated_sample_count, None);
        assert_eq!(scenes[0].issues[0].rating, None);
        assert_eq!(scenes[0].issues[0].series_title, "Series 7");
    }
}
