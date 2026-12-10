//! Bounded creator showcase projection (#6513).
//!
//! `GET /api/v2/creators/showcase` is one authenticated, owner-scoped,
//! read-only projection for the ambient cover gallery. It reuses the
//! canonical creator analytics in the parent module: the headline-role
//! rated population, latest effective personal ratings, stable creator
//! keys, the five-rated-issue reliability threshold and library coverage
//! semantics. A scene's average and count always describe that full
//! population, never the sampled covers.
//!
//! The response is bounded to four ranked creator scenes of six covers plus
//! one unranked mixed-collection scene, and every issue id and cover URL
//! appears at most once. Only stored provider cover URLs are read; there is
//! no ComicVine call and no image proxying here.

use super::*;
use crate::issue_cover::cover_sql;

/// Maximum ranked creator scenes in one showcase response.
pub const MAX_SHOWCASE_CREATOR_SCENES: usize = 4;
/// Maximum covers in one showcase scene.
pub const MAX_SHOWCASE_ISSUES_PER_SCENE: usize = 6;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CreatorShowcaseSceneKind {
    /// A ranked scene for one creator with a rated headline-role population.
    Creator,
    /// The unranked fallback that mixes the remaining collection.
    MixedCollection,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorShowcaseIssue {
    pub issue_id: i64,
    pub thread_id: i64,
    pub thread_title: String,
    pub issue_number: String,
    /// Readable identity, `Series #number`, matching the issue card.
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub personal_rating: Option<f64>,
    /// Stored provider CDN URL.
    pub cover_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorShowcaseScene {
    pub kind: CreatorShowcaseSceneKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creator_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average_rating: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratings_count: Option<i64>,
    /// Whether the rated sample meets `MIN_RATED_FOR_RELIABLE`.
    pub reliable_sample: bool,
    pub issues: Vec<CreatorShowcaseIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorShowcaseResponse {
    /// Ranked creator scenes, at most [`MAX_SHOWCASE_CREATOR_SCENES`].
    pub scenes: Vec<CreatorShowcaseScene>,
    /// Unranked mixed-collection fallback; never carries scene rating.
    #[schema(required)]
    pub mixed_scene: Option<CreatorShowcaseScene>,
    /// The same library-wide coverage the creator summary endpoint reports.
    pub coverage: CreatorSummaryCoverage,
    pub minimum_reliable_sample: i64,
    pub max_creator_scenes: i64,
    pub max_issues_per_scene: i64,
}

/// One ranked creator: its stable key, canonical summary and rated issues.
struct RankedCreator {
    key: String,
    summary: CreatorSummaryItem,
    rated: Vec<(i64, f64)>,
    reliable: bool,
}

/// One rated issue prepared for deterministic descending order.
struct RankedIssue {
    issue_id: i64,
    rating: f64,
    thread_id: i64,
}

/// Ranked creators: a rated headline-role population per creator, ordered by
/// the reliability threshold, then average rating, rated count, display
/// name and stable key, so ties are deterministic.
fn ranked_creators(library: &CreatorLibrary) -> Vec<RankedCreator> {
    let mut creators = Vec::new();
    for creator_id in all_creator_ids(library) {
        let Some(owner) = attribution(library, creator_id) else {
            continue;
        };
        let key = format!("creator:{creator_id}");
        let summary = summary_item(library, creator_id, &key, &owner);
        let ids = creator_headline_rated_ids(library, creator_id, &owner.issue_ids);
        let rated: Vec<(i64, f64)> = ids
            .iter()
            .filter_map(|id| library.ratings.get(id).map(|rating| (*id, *rating)))
            .collect();
        if rated.is_empty() {
            continue;
        }
        creators.push(RankedCreator {
            key,
            reliable: rated.len() >= MIN_RATED_FOR_RELIABLE,
            summary,
            rated,
        });
    }
    creators.sort_by(|a, b| {
        b.reliable
            .cmp(&a.reliable)
            .then_with(|| {
                let a_average = a.summary.average_rating.unwrap_or(f64::NEG_INFINITY);
                let b_average = b.summary.average_rating.unwrap_or(f64::NEG_INFINITY);
                b_average.total_cmp(&a_average)
            })
            .then_with(|| b.summary.ratings_count.cmp(&a.summary.ratings_count))
            .then_with(|| {
                a.summary
                    .display_name
                    .to_lowercase()
                    .cmp(&b.summary.display_name.to_lowercase())
            })
            .then_with(|| a.summary.display_name.cmp(&b.summary.display_name))
            .then_with(|| a.key.cmp(&b.key))
    });
    creators
}

/// The rated issues of one creator, ordered by personal rating descending
/// with deterministic ties (thread, id).
fn ranked_issue_rows(library: &CreatorLibrary, rated: &[(i64, f64)]) -> Vec<RankedIssue> {
    let mut rows: Vec<RankedIssue> = rated
        .iter()
        .map(|(issue_id, rating)| RankedIssue {
            issue_id: *issue_id,
            rating: *rating,
            thread_id: library
                .issue(*issue_id)
                .map(|issue| issue.thread_id)
                .unwrap_or_default(),
        })
        .collect();
    rows.sort_by(|a, b| {
        b.rating
            .total_cmp(&a.rating)
            .then_with(|| a.thread_id.cmp(&b.thread_id))
            .then_with(|| a.issue_id.cmp(&b.issue_id))
    });
    rows
}

fn display_name(issue: &OwnedIssue) -> String {
    if issue.issue_number.trim().is_empty() {
        issue.thread_title.clone()
    } else {
        format!("{} #{}", issue.thread_title, issue.issue_number)
    }
}

/// One showcase issue: owned identity, personal rating when the issue has a
/// latest effective rating, and the stored provider cover URL.
fn scene_issue(
    library: &CreatorLibrary,
    covers: &HashMap<i64, String>,
    issue_id: i64,
    rating: Option<f64>,
) -> Option<CreatorShowcaseIssue> {
    let issue = library.issue(issue_id)?;
    let cover_url = covers.get(&issue_id)?.clone();
    Some(CreatorShowcaseIssue {
        issue_id,
        thread_id: issue.thread_id,
        thread_title: issue.thread_title.clone(),
        issue_number: issue.issue_number.clone(),
        display_name: display_name(issue),
        personal_rating: rating,
        cover_url,
    })
}

/// Shape one bounded scene from already-deduped candidates.
fn scene(
    kind: CreatorShowcaseSceneKind,
    creator_key: Option<String>,
    display_name: Option<String>,
    average_rating: Option<f64>,
    ratings_count: Option<i64>,
    reliable_sample: bool,
    issues: Vec<CreatorShowcaseIssue>,
) -> CreatorShowcaseScene {
    CreatorShowcaseScene {
        kind,
        creator_key,
        display_name,
        average_rating,
        ratings_count,
        reliable_sample,
        issues,
    }
}

/// Unranked fallback: remaining owned issues that still have a stored cover,
/// spread across series, deduplicated by issue id and cover URL. It never
/// carries scene rating fields.
fn build_mixed_scene(
    library: &CreatorLibrary,
    covers: &HashMap<i64, String>,
    used_issues: &HashSet<i64>,
    used_covers: &HashSet<String>,
) -> Option<CreatorShowcaseScene> {
    let mut groups: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for issue in &library.issues {
        if used_issues.contains(&issue.id) || !covers.contains_key(&issue.id) {
            continue;
        }
        if covers
            .get(&issue.id)
            .is_some_and(|cover_url| used_covers.contains(cover_url))
        {
            continue;
        }
        groups.entry(issue.thread_id).or_default().push(issue.id);
    }
    for ids in groups.values_mut() {
        ids.sort_unstable();
    }
    let mut seen_covers: HashSet<String> = used_covers.clone();
    let mut picked: Vec<i64> = Vec::new();
    let longest = groups.values().map(Vec::len).max().unwrap_or(0);
    'rounds: for index in 0..longest {
        for ids in groups.values() {
            let Some(&issue_id) = ids.get(index) else {
                continue;
            };
            let Some(cover_url) = covers.get(&issue_id) else {
                continue;
            };
            if seen_covers.contains(cover_url) {
                continue;
            }
            seen_covers.insert(cover_url.clone());
            picked.push(issue_id);
            if picked.len() == MAX_SHOWCASE_ISSUES_PER_SCENE {
                break 'rounds;
            }
        }
    }
    let issues: Vec<CreatorShowcaseIssue> = picked
        .into_iter()
        .filter_map(|issue_id| {
            scene_issue(
                library,
                covers,
                issue_id,
                library.ratings.get(&issue_id).copied(),
            )
        })
        .collect();
    (!issues.is_empty()).then(|| {
        scene(
            CreatorShowcaseSceneKind::MixedCollection,
            None,
            None,
            None,
            None,
            false,
            issues,
        )
    })
}

/// Build the bounded showcase from a library snapshot and its stored covers.
fn build_showcase(
    library: &CreatorLibrary,
    covers: &HashMap<i64, String>,
) -> CreatorShowcaseResponse {
    let mut used_issues: HashSet<i64> = HashSet::new();
    let mut used_covers: HashSet<String> = HashSet::new();
    let mut scenes = Vec::new();
    for creator in ranked_creators(library) {
        if scenes.len() == MAX_SHOWCASE_CREATOR_SCENES {
            break;
        }
        let mut issues = Vec::new();
        for row in ranked_issue_rows(library, &creator.rated) {
            if issues.len() == MAX_SHOWCASE_ISSUES_PER_SCENE {
                break;
            }
            if used_issues.contains(&row.issue_id) || !covers.contains_key(&row.issue_id) {
                continue;
            }
            let Some(cover_url) = covers.get(&row.issue_id).cloned() else {
                continue;
            };
            if used_covers.contains(&cover_url) {
                continue;
            }
            let Some(issue) = scene_issue(library, covers, row.issue_id, Some(row.rating)) else {
                continue;
            };
            used_issues.insert(row.issue_id);
            used_covers.insert(cover_url);
            issues.push(issue);
        }
        if issues.is_empty() {
            continue;
        }
        scenes.push(scene(
            CreatorShowcaseSceneKind::Creator,
            Some(creator.key),
            Some(creator.summary.display_name),
            creator.summary.average_rating,
            Some(creator.summary.ratings_count),
            creator.reliable,
            issues,
        ));
    }
    let mixed_scene = build_mixed_scene(library, covers, &used_issues, &used_covers);
    CreatorShowcaseResponse {
        scenes,
        mixed_scene,
        coverage: coverage(library),
        minimum_reliable_sample: MIN_RATED_FOR_RELIABLE as i64,
        max_creator_scenes: MAX_SHOWCASE_CREATOR_SCENES as i64,
        max_issues_per_scene: MAX_SHOWCASE_ISSUES_PER_SCENE as i64,
    }
}

/// One set-based read of the stored provider cover for the owned issue ids.
/// The per-issue identity choice matches the Queue/card projection: the
/// confirmed ComicVine identity with the highest confidence, then id.
async fn load_showcase_covers(
    state: &AppState,
    user_id: i32,
    issue_ids: &[i64],
) -> Result<HashMap<i64, String>, ApiError> {
    if issue_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids: Vec<i64> = issue_ids.to_vec();
    let cover = cover_sql("e.metadata_json::jsonb");
    let sql = format!(
        "WITH resolved AS (
             SELECT DISTINCT ON (i.id) i.id::bigint AS issue_id, {cover} AS cover_url
             FROM issues i
             JOIN threads t ON t.id = i.thread_id
             JOIN issue_external_identity_mappings m
               ON m.issue_id = i.id AND m.status = 'confirmed'
             JOIN external_identities e ON e.id = m.external_identity_id
               AND e.entity_type = 'issue'
               AND lower(e.provider) IN ('comicvine', 'comic_vine')
             WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL
                   AND i.id::bigint = ANY($2::bigint[])
             ORDER BY i.id, m.confidence DESC NULLS LAST, m.updated_at DESC, m.id DESC)
         SELECT issue_id, cover_url FROM resolved WHERE cover_url IS NOT NULL"
    );
    let connection = checkout(state).await?;
    let rows = connection
        .query(sql.as_str(), &[&user_id, &ids])
        .await
        .map_err(query_error)?;
    Ok(rows
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect())
}

/// `GET /api/v2/creators/showcase` - bounded, owner-scoped ambient cover
/// scenes. Authentication and ownership come from the shared creator path.
pub async fn get_showcase(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
) -> Result<Json<CreatorShowcaseResponse>, ApiError> {
    let user_id = resolve_user_id(&state, &claims).await?;
    let library = load_library(&state, user_id, LibraryScope::Full, false).await?;
    let issue_ids: Vec<i64> = library.issues.iter().map(|issue| issue.id).collect();
    let covers = load_showcase_covers(&state, user_id, &issue_ids).await?;
    Ok(Json(build_showcase(&library, &covers)))
}

#[utoipa::path(get, path = "/api/v2/creators/showcase", tag = "creators",
    operation_id = "creators_showcase",
    responses((status = 200, description = "Bounded creator showcase", body = CreatorShowcaseResponse),
        (status = 401, description = "Not authenticated")),
    security(("HTTPBearer" = [])))]
pub fn showcase_documentation() {}
