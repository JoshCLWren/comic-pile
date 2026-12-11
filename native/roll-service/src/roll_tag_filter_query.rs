//! Persistence and validation for reader-owned Roll tag constraints.
//!
//! This child only stores settings; it does not change Roll eligibility yet.
//! The Reading List engine remains the only eligibility authority. An absent
//! row and two empty arrays are both the neutral state.
use crate::{db, tags::Tag, ApiError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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
pub(crate) fn validate_request(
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
        return Err(unprocessable(&format!(
            "{field} must not contain duplicates"
        )));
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

/// Reject identifiers the reader cannot see without disclosing whether some
/// other reader's private tag exists.
pub(crate) async fn require_visible_tags(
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
               AND (scope = 'global' OR owner_user_id = $2)",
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
               AND (scope = 'global' OR owner_user_id = $2)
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

pub(crate) async fn response_for(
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn default_selection_is_neutral_and_inactive() {
        let selection = FilterSelection::default();
        assert!(!selection.is_active());
        assert_eq!(selection.include_mode, "any");
        assert!(selection.include_tag_ids.is_empty());
        assert!(selection.exclude_tag_ids.is_empty());
    }
}
