//! Bounded ambient cover scenes for idle surfaces (#6267).
//!
//! Returns reader-owned cover art grouped into rotating creator-themed scenes.
//! This is a read-only projection: no writes, no ComicVine calls, no image
//! proxying. Covers are resolved from canonical stored metadata only.

use crate::{auth::AuthenticatedUser, db, issue_cover, ApiError, AppState};
use axum::{extract::State, Json};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use utoipa::ToSchema;

const MAX_SCENES: usize = 4;
const COVERS_PER_SCENE: usize = 6;
const MIN_RELIABLE_RATED: i64 = 5;
const HEADLINE_ROLES: &[&str] = &[
    "writer", "artist", "penciler", "inker", "colorist", "letterer",
];

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AmbientSceneIssue {
    pub issue_id: i64,
    pub issue_number: String,
    pub thread_id: i64,
    pub thread_title: String,
    pub effective_rating: Option<f64>,
    pub cover_image_url: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AmbientScene {
    /// `creator` or `collection`.
    pub kind: String,
    pub creator_key: Option<String>,
    pub creator_name: Option<String>,
    /// Personal average over the full headline-role rated population for this creator.
    pub average_rating: Option<f64>,
    pub rated_count: i64,
    /// Present when the sample is small or metadata coverage is incomplete.
    pub coverage_note: Option<String>,
    pub issues: Vec<AmbientSceneIssue>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AmbientScenesResponse {
    pub scenes: Vec<AmbientScene>,
}

#[derive(Clone)]
struct RatedIssue {
    issue_id: i64,
    issue_number: String,
    thread_id: i64,
    thread_title: String,
    rating: f64,
    cover_image_url: String,
}

#[derive(Clone)]
struct CreatorAgg {
    creator_key: String,
    creator_name: String,
    /// All rated issue ids (headline roles) for average/count (deduped).
    rated_issue_ids: HashSet<i64>,
    rating_sum: f64,
    /// Issues that also have covers, eligible for display.
    display_issues: Vec<RatedIssue>,
    has_incomplete_metadata: bool,
}

fn is_headline(role: &str) -> bool {
    let r = role.trim().to_ascii_lowercase();
    HEADLINE_ROLES.iter().any(|h| *h == r)
}

fn normalize_name(name: &str) -> String {
    name.trim().to_lowercase()
}

fn creator_key_from(name: &str, external_id: Option<i64>) -> String {
    if let Some(id) = external_id {
        format!("creator:{id}")
    } else {
        format!("name:{}", normalize_name(name))
    }
}

fn push_scene_issue(
    out: &mut Vec<AmbientSceneIssue>,
    seen_issue_ids: &mut HashSet<i64>,
    issue: &RatedIssue,
) {
    if !seen_issue_ids.insert(issue.issue_id) {
        return;
    }
    out.push(AmbientSceneIssue {
        issue_id: issue.issue_id,
        issue_number: issue.issue_number.clone(),
        thread_id: issue.thread_id,
        thread_title: issue.thread_title.clone(),
        effective_rating: Some(issue.rating),
        cover_image_url: issue.cover_image_url.clone(),
    });
}

pub async fn get_ambient_scenes(
    State(state): State<Arc<AppState>>,
    claims: AuthenticatedUser,
) -> Result<Json<AmbientScenesResponse>, ApiError> {
    let user_id = claims.0.user_id();
    let mut client = db::checkout(&state).await?;

    let cover_expr = issue_cover::cover_sql("ei.metadata_json");
    // Owned, non-merged issues with a resolved cover and their latest effective rating.
    // Left join ratings so unrated covered issues can feed the mixed fallback.
    let sql = format!(
        "SELECT i.id::bigint,
                COALESCE(NULLIF(BTRIM(i.issue_number), ''), '#' || i.id::text) AS issue_number,
                i.thread_id::bigint,
                COALESCE(NULLIF(BTRIM(t.title), ''), 'Untitled') AS thread_title,
                {cover_expr} AS cover_image_url,
                r.rating,
                ei.metadata_json->>'creator_credits' AS creator_credits
         FROM issues i
         JOIN threads t ON t.id = i.thread_id
         LEFT JOIN issue_external_identity_mappings m
           ON m.issue_id = i.id AND m.status = 'confirmed'
         LEFT JOIN external_identities ei
           ON ei.id = m.external_identity_id AND ei.provider = 'comicvine'
         LEFT JOIN LATERAL (
           SELECT ev.rating::float8 AS rating
           FROM events ev
           WHERE ev.type = 'rate' AND ev.issue_id = i.id
                 AND ev.rating IS NOT NULL
                 AND ev.context->>'undone_by_snapshot_id' IS NULL
           ORDER BY ev.timestamp DESC, ev.id DESC
           LIMIT 1
         ) r ON true
         WHERE t.user_id = $1
           AND i.merged_into_issue_id IS NULL
         ORDER BY r.rating DESC NULLS LAST, i.id DESC
         LIMIT 800"
    );

    let rows = client
        .query(sql.as_str(), &[&user_id])
        .await
        .map_err(db::query_error)?;

    let mut creators: HashMap<String, CreatorAgg> = HashMap::new();
    let mut mixed_pool: Vec<RatedIssue> = Vec::new();
    let mut seen_mixed: HashSet<i64> = HashSet::new();

    for row in &rows {
        let issue_id: i64 = row.get(0);
        let issue_number: String = row.get(1);
        let thread_id: i64 = row.get(2);
        let thread_title: String = row.get(3);
        let cover_image_url: Option<String> = row.get(4);
        let rating: Option<f64> = row.get(5);
        let credits_raw: Option<String> = row.get(6);

        if let Some(cover) = cover_image_url.as_ref() {
            if seen_mixed.insert(issue_id) {
                mixed_pool.push(RatedIssue {
                    issue_id,
                    issue_number: issue_number.clone(),
                    thread_id,
                    thread_title: thread_title.clone(),
                    rating: rating.unwrap_or(0.0),
                    cover_image_url: cover.clone(),
                });
            }
        }

        let Some(rating_val) = rating else {
            continue;
        };
        // Parse creator credits JSON if present.
        if let Some(raw) = credits_raw.as_deref() {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(raw) {
                if let Some(arr) = parsed.as_array() {
                    for credit in arr {
                        let name = credit
                            .get("creator_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if name.is_empty() {
                            continue;
                        }
                        let roles: Vec<String> = credit
                            .get("roles")
                            .and_then(|v| v.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|r| {
                                        r.as_str().map(|s| s.trim().to_ascii_lowercase())
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        if !roles.iter().any(|r| is_headline(r)) {
                            continue;
                        }
                        let external_id = credit.get("creator_id").and_then(|v| v.as_i64());
                        let key = creator_key_from(name, external_id);
                        let entry = creators.entry(key.clone()).or_insert_with(|| CreatorAgg {
                            creator_key: key,
                            creator_name: name.to_string(),
                            rated_issue_ids: HashSet::new(),
                            rating_sum: 0.0,
                            display_issues: Vec::new(),
                            has_incomplete_metadata: false,
                        });
                        // Count each canonical rated issue once for the creator average (even without cover).
                        if entry.rated_issue_ids.insert(issue_id) {
                            entry.rating_sum += rating_val;
                        }
                        // Display candidates are rated issues with covers only.
                        if let Some(cover) = cover_image_url.as_ref() {
                            if !entry.display_issues.iter().any(|d| d.issue_id == issue_id) {
                                entry.display_issues.push(RatedIssue {
                                    issue_id,
                                    issue_number: issue_number.clone(),
                                    thread_id,
                                    thread_title: thread_title.clone(),
                                    rating: rating_val,
                                    cover_image_url: cover.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // Build creator scenes.
    let mut creator_list: Vec<CreatorAgg> = creators
        .into_values()
        .filter(|c| !c.display_issues.is_empty() && !c.rated_issue_ids.is_empty())
        .collect();

    // Prefer creators with >= 5 rated issues; then others.
    creator_list.sort_by(|a, b| {
        let a_rel = (a.rated_issue_ids.len() as i64) >= MIN_RELIABLE_RATED;
        let b_rel = (b.rated_issue_ids.len() as i64) >= MIN_RELIABLE_RATED;
        b_rel
            .cmp(&a_rel)
            .then_with(|| {
                let a_avg = a.rating_sum / (a.rated_issue_ids.len() as f64);
                let b_avg = b.rating_sum / (b.rated_issue_ids.len() as f64);
                b_avg
                    .partial_cmp(&a_avg)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| b.rated_issue_ids.len().cmp(&a.rated_issue_ids.len()))
            .then_with(|| {
                a.creator_name
                    .to_ascii_lowercase()
                    .cmp(&b.creator_name.to_ascii_lowercase())
            })
    });

    let mut scenes: Vec<AmbientScene> = Vec::new();
    let mut used_issue_ids: HashSet<i64> = HashSet::new();

    for creator in &mut creator_list {
        if scenes.iter().filter(|s| s.kind == "creator").count() >= (MAX_SCENES - 1).max(1) {
            break;
        }
        creator.display_issues.sort_by(|a, b| {
            b.rating
                .partial_cmp(&a.rating)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    a.thread_title
                        .to_ascii_lowercase()
                        .cmp(&b.thread_title.to_ascii_lowercase())
                })
                .then_with(|| a.issue_number.cmp(&b.issue_number))
                .then_with(|| a.issue_id.cmp(&b.issue_id))
        });
        let mut issues: Vec<AmbientSceneIssue> = Vec::new();
        let mut local_seen: HashSet<i64> = HashSet::new();
        for issue in &creator.display_issues {
            if issues.len() >= COVERS_PER_SCENE {
                break;
            }
            // avoid repeating same issue across scenes where possible
            if used_issue_ids.contains(&issue.issue_id) {
                continue;
            }
            if !local_seen.insert(issue.issue_id) {
                continue;
            }
            issues.push(AmbientSceneIssue {
                issue_id: issue.issue_id,
                issue_number: issue.issue_number.clone(),
                thread_id: issue.thread_id,
                thread_title: issue.thread_title.clone(),
                effective_rating: Some(issue.rating),
                cover_image_url: issue.cover_image_url.clone(),
            });
        }
        // if dedupe across scenes left us empty, allow reuse within this scene only
        if issues.is_empty() {
            for issue in &creator.display_issues {
                if issues.len() >= COVERS_PER_SCENE {
                    break;
                }
                if !local_seen.insert(issue.issue_id) {
                    continue;
                }
                issues.push(AmbientSceneIssue {
                    issue_id: issue.issue_id,
                    issue_number: issue.issue_number.clone(),
                    thread_id: issue.thread_id,
                    thread_title: issue.thread_title.clone(),
                    effective_rating: Some(issue.rating),
                    cover_image_url: issue.cover_image_url.clone(),
                });
            }
        }
        if issues.is_empty() {
            continue;
        }
        for i in &issues {
            used_issue_ids.insert(i.issue_id);
        }

        let rated_count = creator.rated_issue_ids.len() as i64;
        let avg = creator.rating_sum / (creator.rated_issue_ids.len() as f64);
        let coverage_note = if rated_count < MIN_RELIABLE_RATED {
            Some("Fewer than 5 rated issues — sample is small.".to_string())
        } else {
            None
        };
        scenes.push(AmbientScene {
            kind: "creator".to_string(),
            creator_key: Some(creator.creator_key.clone()),
            creator_name: Some(creator.creator_name.clone()),
            average_rating: Some((avg * 10.0).round() / 10.0),
            rated_count,
            coverage_note,
            issues,
        });
    }

    // Add one mixed collection scene (unranked / no fabricated rating) when we have covers.
    let mut mixed_issues: Vec<AmbientSceneIssue> = Vec::new();
    let mut mixed_seen: HashSet<i64> = HashSet::new();
    // Prefer variety across series: pick round-robin by thread.
    let mut by_thread: HashMap<i64, Vec<&RatedIssue>> = HashMap::new();
    for issue in &mixed_pool {
        by_thread.entry(issue.thread_id).or_default().push(issue);
    }
    let mut thread_ids: Vec<i64> = by_thread.keys().copied().collect();
    thread_ids.sort();
    let mut idx = 0usize;
    while mixed_issues.len() < COVERS_PER_SCENE && !thread_ids.is_empty() {
        let tid = thread_ids[idx % thread_ids.len()];
        if let Some(list) = by_thread.get_mut(&tid) {
            if let Some(issue) = list.first().copied() {
                list.remove(0);
                if mixed_seen.insert(issue.issue_id) {
                    mixed_issues.push(AmbientSceneIssue {
                        issue_id: issue.issue_id,
                        issue_number: issue.issue_number.clone(),
                        thread_id: issue.thread_id,
                        thread_title: issue.thread_title.clone(),
                        effective_rating: None, // unranked collection scene
                        cover_image_url: issue.cover_image_url.clone(),
                    });
                }
            }
            if list.is_empty() {
                thread_ids.retain(|x| *x != tid);
                if thread_ids.is_empty() {
                    break;
                }
                idx %= thread_ids.len();
                continue;
            }
        }
        idx += 1;
        if idx > 10_000 {
            break;
        }
    }

    if !mixed_issues.is_empty() {
        // Place mixed scene last (or only scene if no creators).
        let mixed = AmbientScene {
            kind: "collection".to_string(),
            creator_key: None,
            creator_name: None,
            average_rating: None,
            rated_count: 0,
            coverage_note: None,
            issues: mixed_issues,
        };
        if scenes.is_empty() {
            scenes.push(mixed);
        } else {
            scenes.push(mixed);
        }
    }

    // Bound total scenes.
    scenes.truncate(MAX_SCENES);

    Ok(Json(AmbientScenesResponse { scenes }))
}
