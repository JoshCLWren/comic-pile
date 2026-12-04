//! Persistence and candidate filtering for reader-owned Roll tag constraints.
//!
//! The Reading List engine remains the only eligibility authority. These
//! settings are applied to its already-evaluated eligible frontiers, never to
//! Queue order, blockers, holds, prerequisites, manual reads or an offer that
//! is already pending. An absent row and two empty arrays are both the neutral
//! state.
use crate::{
    auth::AuthenticatedUser, db, reading_constraints::EligibleFrontier, tags::Tag, ApiError,
    AppState,
};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Maximum number of tag identifiers in either direction.
pub(crate) const MAX_ROLL_TAG_FILTERS: usize = 100;

const ANY: &str = "any";
const ALL: &str = "all";

/// Stored constraint read used by the Roll consumers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FilterSelection {
    pub include_mode: String,
    pub include_tag_ids: Vec<i32>,
    pub exclude_tag_ids: Vec<i32>,
}

impl Default for FilterSelection {
    fn default() -> Self {
        Self {
            include_mode: ANY.to_string(),
            include_tag_ids: vec![],
            exclude_tag_ids: vec![],
        }
    }
}

impl FilterSelection {
    /// Filters exist only when the reader chose at least one tag.
    pub(crate) fn is_active(&self) -> bool {
        !self.include_tag_ids.is_empty() || !self.exclude_tag_ids.is_empty()
    }
}

/// Eligible frontiers after the reader's tag constraints, plus whether any
/// constraint was active so an empty pool can be reported truthfully.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FilteredFrontiers {
    pub frontiers: Vec<EligibleFrontier>,
    pub filters_active: bool,
}

/// One persisted Roll tag-filter setting.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RollTagFiltersResponse {
    /// `any` when one matching include tag is enough, `all` when every include
    /// tag must be effective on the candidate.
    pub include_mode: String,
    /// Visible include tags in canonical tag order.
    pub include_tags: Vec<Tag>,
    /// Visible exclude tags in canonical tag order. Exclusion wins over
    /// inclusion when both match.
    pub exclude_tags: Vec<Tag>,
    /// False for the neutral state, when no Roll face is constrained.
    pub active: bool,
}

/// Full replacement of the reader's persistent Roll tag constraints.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct UpdateRollTagFiltersRequest {
    /// `any` or `all`; defaults to `any`.
    #[serde(default = "default_include_mode")]
    pub include_mode: String,
    /// Tags that must be effective on a candidate. Empty means unrestricted.
    #[serde(default)]
    pub include_tag_ids: Vec<i32>,
    /// Tags that remove a candidate. Exclusion wins over inclusion.
    #[serde(default)]
    pub exclude_tag_ids: Vec<i32>,
}

fn default_include_mode() -> String {
    ANY.to_string()
}

fn unprocessable(detail: &str) -> ApiError {
    ApiError::Unprocessable(detail.to_string())
}

/// Reject non-positive values, over-long input and unknown modes at the edge.
fn validate_request(
    request: &UpdateRollTagFiltersRequest,
) -> Result<FilterSelection, ApiError> {
    let mode = request.include_mode.trim().to_ascii_lowercase();
    if mode != ANY && mode != ALL {
        return Err(unprocessable("include_mode must be any or all"));
    }
    let include = bounded_ids(&request.include_tag_ids, "include_tag_ids")?;
    let exclude = bounded_ids(&request.exclude_tag_ids, "exclude_tag_ids")?;
    Ok(FilterSelection {
        include_mode: mode,
        include_tag_ids: include,
        exclude_tag_ids: exclude,
    })
}

fn bounded_ids(ids: &[i32], field: &str) -> Result<Vec<i32>, ApiError> {
    if ids.len() > MAX_ROLL_TAG_FILTERS {
        return Err(unprocessable(&format!(
            "{field} must contain at most {MAX_ROLL_TAG_FILTERS} tags"
        )));
    }
    let unique: BTreeSet<i32> = ids.iter().copied().collect();
    if unique.len() != ids.len() {
        return Err(unprocessable(&format!("{field} must not contain duplicates")));
    }
    if unique.iter().any(|id| *id <= 0) {
        return Err(unprocessable(&format!(
            "{field} must contain positive tag identifiers"
        )));
    }
    Ok(unique.into_iter().collect())
}

/// Read the stored setting. A missing row is the neutral state.
pub(crate) async fn load_selection(
    conn: &deadpool_postgres::Object,
    user_id: i32,
) -> Result<FilterSelection, ApiError> {
    let row = conn
        .query_opt(
            "SELECT include_mode, include_tag_ids, exclude_tag_ids
             FROM roll_tag_filters WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else {
        return Ok(FilterSelection::default());
    };
    let include_mode: String = row.try_get(0).map_err(db::query_error)?;
    if include_mode != ANY && include_mode != ALL {
        return Err(ApiError::Internal(
            "Invalid Roll tag filter setting".to_string(),
        ));
    }
    Ok(FilterSelection {
        include_mode,
        include_tag_ids: row.try_get(1).map_err(db::query_error)?,
        exclude_tag_ids: row.try_get(2).map_err(db::query_error)?,
    })
}

/// Apply the pure constraint to already-evaluated frontiers, loading the
/// effective tags of only those candidate issues in one set-based statement.
pub(crate) async fn filter_frontiers(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    candidates: &[EligibleFrontier],
) -> Result<FilteredFrontiers, ApiError> {
    let selection = load_selection(conn, user_id).await?;
    if !selection.is_active() || candidates.is_empty() {
        return Ok(FilteredFrontiers {
            frontiers: candidates.to_vec(),
            filters_active: selection.is_active(),
        });
    }
    let issue_ids: Vec<i32> = candidates.iter().map(|item| item.issue_id).collect();
    let effective = effective_issue_tags(conn, user_id, &issue_ids).await?;
    Ok(FilteredFrontiers {
        frontiers: select_frontiers(candidates, &selection, &effective),
        filters_active: true,
    })
}

/// The pure candidate constraint: exclusion wins, then ANY/ALL inclusion.
pub(crate) fn select_frontiers(
    candidates: &[EligibleFrontier],
    selection: &FilterSelection,
    effective: &BTreeMap<i32, BTreeSet<i32>>,
) -> Vec<EligibleFrontier> {
    if !selection.is_active() {
        return candidates.to_vec();
    }
    let include: BTreeSet<i32> = selection.include_tag_ids.iter().copied().collect();
    let exclude: BTreeSet<i32> = selection.exclude_tag_ids.iter().copied().collect();
    candidates
        .iter()
        .filter(|candidate| {
            let tags = effective.get(&candidate.issue_id);
            let has = |tag_id: &i32| tags.is_some_and(|tags| tags.contains(tag_id));
            if exclude.iter().any(has) {
                return false;
            }
            if include.is_empty() {
                return true;
            }
            if selection.include_mode == ALL {
                include.iter().all(has)
            } else {
                include.iter().any(has)
            }
        })
        .copied()
        .collect()
}

/// Effective visible tags for the bounded candidate issues: direct Issue,
/// owning Thread, and an owned ContinuityPlan reached through either the
/// retained snapshot or the plan's linked authoritative Reading List.
async fn effective_issue_tags(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    issue_ids: &[i32],
) -> Result<BTreeMap<i32, BTreeSet<i32>>, ApiError> {
    if issue_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let rows = conn
        .query(
            r#"WITH candidate_issues AS (
                   SELECT i.id AS issue_id, i.thread_id
                   FROM issues i
                   JOIN threads t ON t.id = i.thread_id
                   WHERE i.id = ANY($1::int[]) AND t.user_id = $2
               ),
               candidate_plans AS (
                   SELECT DISTINCT rpi.issue_id, cp.id AS plan_id
                   FROM candidate_issues ci
                   JOIN reading_plan_issues rpi ON rpi.issue_id = ci.issue_id
                   JOIN continuity_plans cp ON cp.id = rpi.plan_id AND cp.user_id = $2
                   UNION
                   SELECT DISTINCT e.issue_id, cp.id
                   FROM candidate_issues ci
                   JOIN custom_cbl_entries e ON e.issue_id = ci.issue_id
                   JOIN custom_cbl_lists l ON l.id = e.list_id AND l.user_id = $2
                   JOIN reading_plan_sources s ON s.custom_cbl_list_id = l.id
                   JOIN continuity_plans cp ON cp.id = s.plan_id AND cp.user_id = $2
               )
               SELECT DISTINCT sources.issue_id, assignment.tag_id
               FROM (
                   SELECT issue_id, 'Issue'::text AS target_type, issue_id AS target_id
                   FROM candidate_issues
                   UNION ALL
                   SELECT issue_id, 'Thread'::text, thread_id
                   FROM candidate_issues
                   UNION ALL
                   SELECT issue_id, 'ContinuityPlan'::text, plan_id
                   FROM candidate_plans
               ) sources
               JOIN tag_assignments assignment
                 ON assignment.target_type = sources.target_type
                AND assignment.target_id = sources.target_id
               JOIN tags tag ON tag.id = assignment.tag_id
               WHERE tag.scope = 'global'
                  OR (tag.scope = 'private' AND tag.owner_user_id = $2)"#,
            &[&issue_ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut result: BTreeMap<i32, BTreeSet<i32>> = BTreeMap::new();
    for row in rows {
        let issue_id: i32 = row.try_get(0).map_err(db::query_error)?;
        let tag_id: i32 = row.try_get(1).map_err(db::query_error)?;
        result.entry(issue_id).or_default().insert(tag_id);
    }
    Ok(result)
}

/// Reject identifiers the reader cannot see without disclosing whether some
/// other reader's private tag exists.
async fn require_visible_tags(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    selection: &FilterSelection,
) -> Result<(), ApiError> {
    let requested: BTreeSet<i32> = selection
        .include_tag_ids
        .iter()
        .chain(&selection.exclude_tag_ids)
        .copied()
        .collect();
    if requested.is_empty() {
        return Ok(());
    }
    let ids: Vec<i32> = requested.into_iter().collect();
    let rows = conn
        .query(
            "SELECT id FROM tags
             WHERE id = ANY($1::int[])
               AND (scope = 'global' OR (scope = 'private' AND owner_user_id = $2))",
            &[&ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    if rows.len() != ids.len() {
        return Err(unprocessable(
            "One or more Roll filter tags are not available",
        ));
    }
    Ok(())
}

/// Load the visible tag objects for the stored arrays in canonical order.
async fn visible_tags(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    ids: &[i32],
) -> Result<Vec<Tag>, ApiError> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let rows = conn
        .query(
            "SELECT id, name, normalized_name, scope, owner_user_id, color,
                    created_at::text, updated_at::text
             FROM tags
             WHERE id = ANY($1::int[])
               AND (scope = 'global' OR (scope = 'private' AND owner_user_id = $2))
             ORDER BY scope DESC, normalized_name, id",
            &[&ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| Tag {
            id: row.get(0),
            name: row.get(1),
            normalized_name: row.get(2),
            scope: row.get(3),
            owner_user_id: row.get(4),
            color: row.get(5),
            created_at: row.get(6),
            updated_at: row.get(7),
        })
        .collect())
}

async fn response_for(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    selection: FilterSelection,
) -> Result<RollTagFiltersResponse, ApiError> {
    let include_tags = visible_tags(conn, user_id, &selection.include_tag_ids).await?;
    let exclude_tags = visible_tags(conn, user_id, &selection.exclude_tag_ids).await?;
    Ok(RollTagFiltersResponse {
        active: selection.is_active(),
        include_mode: selection.include_mode,
        include_tags,
        exclude_tags,
    })
}

/// GET /api/v2/roll/tag-filters
pub async fn get_tag_filters(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<RollTagFiltersResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let user_id = user.id();
    let selection = load_selection(&conn, user_id).await?;
    Ok(Json(response_for(&conn, user_id, selection).await?))
}

/// PUT /api/v2/roll/tag-filters
pub async fn put_tag_filters(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<UpdateRollTagFiltersRequest>,
) -> Result<Json<RollTagFiltersResponse>, ApiError> {
    let selection = validate_request(&request)?;
    let conn = db::checkout(&state).await?;
    let user_id = user.id();
    require_visible_tags(&conn, user_id, &selection).await?;
    conn.execute(
        "INSERT INTO roll_tag_filters
             (user_id, include_mode, include_tag_ids, exclude_tag_ids, updated_at)
         VALUES ($1, $2, $3, $4, now())
         ON CONFLICT (user_id) DO UPDATE
         SET include_mode = EXCLUDED.include_mode,
             include_tag_ids = EXCLUDED.include_tag_ids,
             exclude_tag_ids = EXCLUDED.exclude_tag_ids,
             updated_at = now()",
        &[
            &user_id,
            &selection.include_mode,
            &selection.include_tag_ids,
            &selection.exclude_tag_ids,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(Json(response_for(&conn, user_id, selection).await?))
}

/// Documentation-only operation for the mounted v2 Roll tag-filter read.
#[utoipa::path(
    get,
    path = "/api/v2/roll/tag-filters",
    tag = "roll",
    description = "The reader's persistent Roll include/exclude tag constraint. An absent setting is neutral.",
    responses(
        (status = 200, description = "Current persistent Roll tag constraint", body = RollTagFiltersResponse),
        (status = 401, description = "Not authenticated"),
        (status = 500, description = "Invalid native Roll projection"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_tag_filters_documentation() {}

/// Documentation-only operation for the mounted v2 Roll tag-filter write.
#[utoipa::path(
    put,
    path = "/api/v2/roll/tag-filters",
    tag = "roll",
    description = "Replace the reader's persistent Roll include/exclude tag constraint. Inclusion is ANY or ALL and exclusion always wins.",
    request_body = UpdateRollTagFiltersRequest,
    responses(
        (status = 200, description = "Saved persistent Roll tag constraint", body = RollTagFiltersResponse),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid bound, mode, duplicate or unavailable tag"),
        (status = 500, description = "Invalid native Roll projection"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn put_tag_filters_documentation() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn frontier(thread_id: i32) -> EligibleFrontier {
        EligibleFrontier {
            thread_id,
            issue_id: thread_id * 10,
            queue_position: thread_id,
        }
    }

    fn selection(mode: &str, include: &[i32], exclude: &[i32]) -> FilterSelection {
        FilterSelection {
            include_mode: mode.to_string(),
            include_tag_ids: include.to_vec(),
            exclude_tag_ids: exclude.to_vec(),
        }
    }

    fn tags(values: &[i32]) -> BTreeSet<i32> {
        values.iter().copied().collect()
    }

    #[test]
    fn neutral_selection_preserves_every_candidate_in_order() {
        let candidates = vec![frontier(1), frontier(2), frontier(3)];
        assert_eq!(
            select_frontiers(&candidates, &selection("any", &[], &[]), &BTreeMap::new()),
            candidates
        );
    }

    #[test]
    fn inclusion_any_needs_one_matching_effective_tag() {
        let candidates = vec![frontier(1), frontier(2), frontier(3)];
        let effective = BTreeMap::from([
            (10, tags(&[1])),
            (20, tags(&[2, 3])),
            (30, BTreeSet::new()),
        ]);
        assert_eq!(
            select_frontiers(&candidates, &selection("any", &[3, 9], &[]), &effective),
            vec![frontier(2)]
        );
    }

    #[test]
    fn inclusion_all_needs_every_matching_effective_tag() {
        let candidates = vec![frontier(1), frontier(2), frontier(3)];
        let effective = BTreeMap::from([
            (10, tags(&[1, 2])),
            (20, tags(&[1])),
            (30, tags(&[1, 2, 3])),
        ]);
        assert_eq!(
            select_frontiers(&candidates, &selection("all", &[1, 2], &[]), &effective),
            vec![frontier(1), frontier(3)]
        );
    }

    #[test]
    fn exclusion_wins_when_the_same_tag_matches_inclusion() {
        let candidates = vec![frontier(1), frontier(2)];
        let effective = BTreeMap::from([(10, tags(&[1, 2])), (20, tags(&[1]))]);
        assert_eq!(
            select_frontiers(&candidates, &selection("any", &[1], &[2]), &effective),
            vec![frontier(2)]
        );
    }

    #[test]
    fn exclusion_alone_removes_only_matching_candidates() {
        let candidates = vec![frontier(1), frontier(2), frontier(3)];
        let effective = BTreeMap::from([(10, tags(&[7])), (20, tags(&[8]))]);
        assert_eq!(
            select_frontiers(&candidates, &selection("any", &[], &[7]), &effective),
            vec![frontier(2), frontier(3)]
        );
    }

    #[test]
    fn request_validation_bounds_mode_and_duplicate_input() {
        let oversized = UpdateRollTagFiltersRequest {
            include_mode: "any".into(),
            include_tag_ids: (1..=101).collect(),
            exclude_tag_ids: vec![],
        };
        assert!(validate_request(&oversized).is_err());
        for (mode, valid) in [("any", true), ("ALL", true), ("some", false)] {
            let request = UpdateRollTagFiltersRequest {
                include_mode: mode.into(),
                include_tag_ids: vec![],
                exclude_tag_ids: vec![],
            };
            assert_eq!(validate_request(&request).is_ok(), valid, "{mode}");
        }
        let duplicate = UpdateRollTagFiltersRequest {
            include_mode: "any".into(),
            include_tag_ids: vec![1, 1],
            exclude_tag_ids: vec![],
        };
        assert!(validate_request(&duplicate).is_err());
        let nonpositive = UpdateRollTagFiltersRequest {
            include_mode: "any".into(),
            include_tag_ids: vec![0],
            exclude_tag_ids: vec![],
        };
        assert!(validate_request(&nonpositive).is_err());
    }
}
