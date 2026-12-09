//! Bounded creator showcase projection (#6513).
//!
//! `GET /api/v2/creators/showcase` is one authenticated, owner-scoped,
//! read-only projection for the ambient cover gallery. It reuses the canonical
//! creator analytics in the parent module: the headline-role rated population,
//! latest effective personal ratings, stable creator keys, the five-rated-issue
//! reliability threshold and library coverage semantics. A scene's average and
//! count always describe that full population, never the sampled covers.
//!
//! The response is bounded to four ranked creator scenes of six covers plus one
//! unranked mixed-collection scene, and every issue id and cover URL appears at
//! most once. Only stored provider cover URLs are read; there is no ComicVine
//! call and no image proxying here.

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
    /// Stored provider CDN URL; issues without one are omitted.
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
    /// Whether the rated sample meets [`MIN_RATED_FOR_RELIABLE`].
    pub reliable_sample: bool,
    pub issues: Vec<CreatorShowcaseIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorShowcaseResponse {
    /// Ranked creator scenes, at most [`MAX_SHOWCASE_CREATOR_SCENES`].
    pub scenes: Vec<CreatorShowcaseScene>,
    /// Unranked mixed-collection fallback; never carries a scene rating.
    #[schema(required)]
    pub mixed_scene: Option<CreatorShowcaseScene>,
    /// The same library-wide coverage the creator summary endpoint reports.
    pub coverage: CreatorSummaryCoverage,
    pub minimum_reliable_sample: i64,
    pub max_creator_scenes: i64,
    pub max_issues_per_scene: i64,
}

#[derive(Debug, Clone)]
struct RankedCreator {
    key: String,
    summary: CreatorSummaryItem,
    rated: Vec<(i64, f64)>,
    reliable: bool,
}

/// One rated issue prepared for deterministic descending order.
#[derive(Debug, Clone)]
struct RatedIssue {
    issue_id: i64,
    rating: f64,
    thread_title_lower: String,
    thread_title: String,
    thread_id: i64,
}

fn rated_issues(library: &CreatorLibrary, rated: &[(i64, f64)]) -> Vec<RatedIssue> {
    let mut rows: Vec<RatedIssue> = rated
        .iter()
        .map(|(issue_id, rating)| {
            let issue = library.issue(*issue_id);
            RatedIssue {
                issue_id: *issue_id,
                rating: *rating,
                thread_title_lower: issue
                    .map(|i| i.thread_title.to_lowercase())
                    .unwrap_or_default(),
                thread_title: issue.map(|i| i.thread_title.clone()).unwrap_or_default(),
                thread_id: issue.map(|i| i.thread_id).unwrap_or_default(),
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.rating
            .total_cmp(&a.rating)
            .then_with(|| a.thread_title_lower.cmp(&b.thread_title_lower))
            .then_with(|| a.thread_title.cmp(&b.thread_title))
            .then_with(|| a.thread_id.cmp(&b.thread_id))
            .then_with(|| a.issue_id.cmp(&b.issue_id))
    });
    rows
}

/// Creators with a rated headline-role population. Creators at or above the
/// reliability threshold are preferred, then ordered by average descending,
/// rated count descending, display name and stable key.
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
                b.summary
                    .average_rating
                    .unwrap_or(0.0)
                    .total_cmp(&a.summary.average_rating.unwrap_or(0.0))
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

fn display_name(issue: &OwnedIssue) -> String {
    if issue.issue_number.trim().is_empty() {
        issue.thread_title.clone()
    } else {
        format!("{} #{}", issue.thread_title, issue.issue_number)
    }
}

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

/// Unranked fallback: round-robin across series so the mixed scene is not one
/// series repeated, with no scene-level rating and no fabricated identity.
fn build_mixed_scene(
    library: &CreatorLibrary,
    covers: &HashMap<i64, String>,
    used_issues: &HashSet<i64>,
    used_covers: &HashSet<String>,
) -> Option<CreatorShowcaseScene> {
    let mut groups: BTreeMap<(String, String, i64), Vec<i64>> = BTreeMap::new();
    for issue in &library.issues {
        if used_issues.contains(&issue.id) || !covers.contains_key(&issue.id) {
            continue;
        }
        groups
            .entry((
                issue.thread_title.to_lowercase(),
                issue.thread_title.clone(),
                issue.thread_id,
            ))
            .or_default()
            .push(issue.id);
    }
    let mut groups: Vec<Vec<i64>> = groups.into_values().collect();
    for ids in &mut groups {
        ids.sort_unstable();
    }
    let mut seen_covers: HashSet<String> = used_covers.clone();
    let mut picked: Vec<i64> = Vec::new();
    let longest = groups.iter().map(Vec::len).max().unwrap_or(0);
    'rounds: for index in 0..longest {
        for group in &groups {
            let Some(issue_id) = group.get(index).copied() else {
                continue;
            };
            let Some(cover) = covers.get(&issue_id) else {
                continue;
            };
            if seen_covers.contains(cover) {
                continue;
            }
            seen_covers.insert(cover.clone());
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
    (!issues.is_empty()).then(|| CreatorShowcaseScene {
        kind: CreatorShowcaseSceneKind::MixedCollection,
        creator_key: None,
        display_name: None,
        average_rating: None,
        ratings_count: None,
        reliable_sample: false,
        issues,
    })
}

/// Shape one bounded showcase from an already-deduped creator library and its
/// stored covers. Pure so ranking and deduplication are unit-testable.
pub(crate) fn build_showcase(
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
        for row in rated_issues(library, &creator.rated) {
            if issues.len() == MAX_SHOWCASE_ISSUES_PER_SCENE {
                break;
            }
            if used_issues.contains(&row.issue_id) {
                continue;
            }
            let Some(cover) = covers.get(&row.issue_id) else {
                continue;
            };
            if used_covers.contains(cover) {
                continue;
            }
            let Some(issue) = scene_issue(library, covers, row.issue_id, Some(row.rating)) else {
                continue;
            };
            used_issues.insert(row.issue_id);
            used_covers.insert(cover.clone());
            issues.push(issue);
        }
        if issues.is_empty() {
            continue;
        }
        scenes.push(CreatorShowcaseScene {
            kind: CreatorShowcaseSceneKind::Creator,
            creator_key: Some(creator.key),
            display_name: Some(creator.summary.display_name),
            average_rating: creator.summary.average_rating,
            ratings_count: Some(creator.summary.ratings_count),
            reliable_sample: creator.reliable,
            issues,
        });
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

/// One set-based read of stored provider covers for the owned issue ids. The
/// per-issue identity choice matches the Queue/card projection.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(id: i64, thread_id: i64, title: &str, number: &str) -> OwnedIssue {
        OwnedIssue {
            id,
            status: "read".to_string(),
            thread_id,
            thread_title: title.to_string(),
            issue_number: number.to_string(),
            queue_position: 1,
            position: 1,
        }
    }

    fn credit(external_id: i64, role: &str, name: &str) -> CreatorCredit {
        CreatorCredit {
            external_id,
            roles: vec![role.to_string()],
            display_name: name.to_string(),
        }
    }

    fn library() -> CreatorLibrary {
        let issues = vec![
            issue(1, 10, "Alpha", "1"),
            issue(2, 10, "Alpha", "2"),
            issue(3, 20, "Beta", "1"),
            issue(4, 20, "Beta", "2"),
        ];
        let index = issues
            .iter()
            .enumerate()
            .map(|(position, issue)| (issue.id, position))
            .collect();
        CreatorLibrary {
            issues,
            issue_index: index,
            credits: HashMap::from([
                (1, vec![credit(7, "writer", "Sam Writer")]),
                (2, vec![credit(7, "writer", "Sam Writer")]),
                (3, vec![credit(8, "artist", "Alex Artist")]),
                (4, vec![credit(8, "artist", "Alex Artist")]),
            ]),
            ratings: HashMap::from([(1, 5.0), (2, 4.0), (3, 4.5), (4, 4.5)]),
            rating_timestamps: HashMap::new(),
            metadata_issues: HashSet::from([1, 2, 3, 4]),
            missing_rating_causes: HashMap::new(),
            coverage_override: None,
        }
    }

    fn covers(ids: &[i64]) -> HashMap<i64, String> {
        ids.iter()
            .map(|id| (*id, format!("https://cdn.example.test/{id}.jpg")))
            .collect()
    }

    #[test]
    fn ranked_scenes_use_the_full_population_and_dedupe_covers() {
        let response = build_showcase(&library(), &covers(&[1, 2, 3, 4]));
        assert_eq!(response.scenes.len(), 2);
        let first = &response.scenes[0];
        assert_eq!(first.creator_key.as_deref(), Some("creator:8"));
        assert_eq!(first.average_rating, Some(4.5));
        assert_eq!(first.ratings_count, Some(2));
        assert_eq!(first.issues.len(), 2);
        let second = &response.scenes[1];
        assert_eq!(second.creator_key.as_deref(), Some("creator:7"));
        assert_eq!(second.average_rating, Some(4.5));
        assert_eq!(second.ratings_count, Some(2));
        assert_eq!(second.issues[0].issue_id, 1, "rating desc");
        assert_eq!(second.issues[1].issue_id, 2);
        assert!(response.mixed_scene.is_none(), "all covers consumed");
    }

    #[test]
    fn mixed_fallback_has_no_rating_fields_and_skips_used_covers() {
        let mut library = library();
        library.ratings.clear();
        let response = build_showcase(&library, &covers(&[1, 2, 3, 4]));
        assert!(response.scenes.is_empty());
        let mixed = response.mixed_scene.expect("fallback");
        assert_eq!(mixed.kind, CreatorShowcaseSceneKind::MixedCollection);
        assert_eq!(mixed.average_rating, None);
        assert_eq!(mixed.ratings_count, None);
        assert!(mixed.creator_key.is_none());
        let ids: HashSet<i64> = mixed.issues.iter().map(|issue| issue.issue_id).collect();
        assert_eq!(ids.len(), mixed.issues.len());
        let urls: HashSet<&str> = mixed
            .issues
            .iter()
            .map(|issue| issue.cover_url.as_str())
            .collect();
        assert_eq!(urls.len(), mixed.issues.len());
        assert!(mixed
            .issues
            .iter()
            .all(|issue| issue.personal_rating.is_none()));
    }
}
