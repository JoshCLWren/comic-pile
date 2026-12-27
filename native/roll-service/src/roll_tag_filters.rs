//! Reader-owned persistent Roll include/exclude tag constraint (#6510).
//!
//! This child only stores settings; it does not change eligibility yet.
//! The constraint is owner-scoped and accepts only tags visible to the reader
//! (global or the reader's own private tags).

use crate::{auth::{AuthenticatedUser, VerifiedAccessClaims}, db, tags::Tag, ApiError, AppState};
use axum::{extract::{Query, State}, Json};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Maximum number of tag identifiers in either direction.
pub(crate) const MAX_ROLL_TAG_FILTERS: usize = 100;

const ANY: &str = "any";
const ALL: &str = "all";

/// Stored constraint read/write shape.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FilterSelection {
    include_mode: String,
    include_tag_ids: Vec<i32>,
    exclude_tag_ids: Vec<i32>,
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
    fn is_active(&self) -> bool {
        !self.include_tag_ids.is_empty() || !self.exclude_tag_ids.is_empty()
    }
}

/// One persisted Roll tag-filter setting.
#[derive(Debug, Serialize, utoipa::ToSchema)]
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub die_state: Option<crate::roll_resources::RollDieStateResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eligible_issue_ids: Option<crate::roll_resources::RollEligibleIssueIdsResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_version: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snoozed_thread_ids: Option<Vec<i32>>,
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

fn validate_request(request: &UpdateRollTagFiltersRequest) -> Result<FilterSelection, ApiError> {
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

async fn load_selection(
    conn: &impl deadpool_postgres::GenericClient,
    user_id: i32,
) -> Result<FilterSelection, ApiError> {
    let row = conn
        .query_opt(
            // #7895/#7899: tag ids come from the join table, in canonical
            // ascending order.
            "SELECT f.include_mode,
                    ARRAY(SELECT t.tag_id FROM roll_tag_filter_tags t
                          WHERE t.user_id = f.user_id AND t.mode = 'include'
                          ORDER BY t.tag_id),
                    ARRAY(SELECT t.tag_id FROM roll_tag_filter_tags t
                          WHERE t.user_id = f.user_id AND t.mode = 'exclude'
                          ORDER BY t.tag_id)
             FROM roll_tag_filters f WHERE f.user_id = $1",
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
        die_state: None,
        eligible_issue_ids: None,
        pool_version: None,
        snoozed_thread_ids: None,
    })
}

/// GET /api/v2/roll/tagFilters
#[utoipa::path(
    get,
    path = "/api/v2/roll/tagFilters",
    tag = "roll",
    operation_id = "get_tag_filters",
    description = "The reader's persistent Roll include/exclude tag constraint. An absent setting is neutral.",
    responses(
        (status = 200, description = "Current persistent Roll tag constraint", body = RollTagFiltersResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 500, description = "Invalid native Roll projection", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_tag_filters(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<RollTagFiltersResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let user_id = user.id();
    let selection = load_selection(&conn, user_id).await?;
    Ok(Json(response_for(&conn, user_id, selection).await?))
}

/// PUT /api/v2/roll/tagFilters
#[utoipa::path(
    put,
    path = "/api/v2/roll/tagFilters",
    tag = "roll",
    operation_id = "put_tag_filters",
    description = "Replace the reader's persistent Roll include/exclude tag constraint. Inclusion is ANY or ALL and exclusion always wins.",
    request_body = UpdateRollTagFiltersRequest,
    params(crate::roll_resources::EligibleIssueIdsQuery),
    responses(
        (status = 200, description = "Saved persistent Roll tag constraint", body = RollTagFiltersResponse),
        (status = 400, description = "Body is not valid JSON (plain text)"),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 422, description = "Invalid bound, mode, duplicate or unavailable tag, or the JSON body does not match the request schema (plain text)", body = crate::ErrorBody<'static>),
        (status = 500, description = "Invalid native Roll projection", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn put_tag_filters(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    claims: VerifiedAccessClaims,
    Query(query): Query<crate::roll_resources::EligibleIssueIdsQuery>,
    Json(request): Json<UpdateRollTagFiltersRequest>,
) -> Result<Json<RollTagFiltersResponse>, ApiError> {
    let selection = validate_request(&request)?;
    let snoozed = crate::thread_snoozes::parse_snoozed(query.snoozed.as_deref())?;
    let mut conn = db::checkout(&state).await?;
    let user_id = user.id();
    require_visible_tags(&conn, user_id, &selection).await?;
    let tx = conn.transaction().await.map_err(db::query_error)?;
    tx.execute(
        "INSERT INTO roll_tag_filters (user_id, include_mode, updated_at)
         VALUES ($1, $2, now())
         ON CONFLICT (user_id) DO UPDATE
         SET include_mode = EXCLUDED.include_mode,
             updated_at = now()",
        &[&user_id, &selection.include_mode],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM roll_tag_filter_tags WHERE user_id = $1",
        &[&user_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "INSERT INTO roll_tag_filter_tags (user_id, tag_id, mode)
         SELECT $1::int4, tag_id, 'include' FROM unnest($2::int[]) AS tag_id
         UNION ALL
         SELECT $1::int4, tag_id, 'exclude' FROM unnest($3::int[]) AS tag_id
         ON CONFLICT DO NOTHING",
        &[
            &user_id,
            &selection.include_tag_ids,
            &selection.exclude_tag_ids,
        ],
    )
    .await
    .map_err(db::query_error)?;
    // The roll_tag_filters update increments the pool version while the
    // user's filter row is locked. Do not attach another concurrent write's
    // projection to ours.
    let committed_version = crate::roll_resources::pool_version::roll_pool_version(&tx, user_id).await?;
    let stored = load_selection(&tx, user_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    let mut response = response_for(&conn, user_id, stored).await?;
    drop(conn);
    use crate::roll_resources::mutation_projection::{die_projection, eligible_projection};
    // The write has committed. A failed projection must not report the save
    // as failed; older clients and partial responses use the existing GETs.
    match tokio::try_join!(
        die_projection(&state, &claims),
        eligible_projection(&state, &claims, &snoozed),
    ) {
        Ok((die, (pool, _))) if pool.pool_version == committed_version && die.die == pool.die => {
            response.pool_version = Some(pool.pool_version);
            response.die_state = Some(die);
            response.eligible_issue_ids = Some(pool);
            response.snoozed_thread_ids = Some(snoozed.into_iter().collect());
        }
        Ok(_) => {},
        Err(error) => tracing::warn!(?error, "Roll tag-filter save committed but projection unavailable"),
    }
    Ok(Json(response))
}

/// The documented operations in this module, registered from their handlers
/// for both the application router and the canonical OpenAPI document (#6758).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(get_tag_filters, put_tag_filters))
}

#[cfg(test)]
mod join_read_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openapi_publishes_tag_filter_paths_and_schemas() {
        let document = serde_json::to_value(crate::openapi::canonical_openapi())
            .expect("canonical OpenAPI document");
        let operation = &document["paths"]["/api/v2/roll/tagFilters"];
        assert!(operation["get"].is_object(), "missing GET documentation");
        assert!(operation["put"].is_object(), "missing PUT documentation");
        assert!(
            document["components"]["schemas"]["RollTagFiltersResponse"].is_object(),
            "missing RollTagFiltersResponse schema"
        );
        assert!(
            document["components"]["schemas"]["UpdateRollTagFiltersRequest"].is_object(),
            "missing UpdateRollTagFiltersRequest schema"
        );
    }

    #[test]
    fn validate_request_rejects_unknown_mode() {
        let err = validate_request(&UpdateRollTagFiltersRequest {
            include_mode: "nope".to_string(),
            include_tag_ids: vec![],
            exclude_tag_ids: vec![],
        })
        .expect_err("bad mode");
        assert_eq!(err.status(), axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn validate_request_normalizes_mode_and_sorts_ids() {
        let selection = validate_request(&UpdateRollTagFiltersRequest {
            include_mode: " ALL ".to_string(),
            include_tag_ids: vec![2, 1],
            exclude_tag_ids: vec![5],
        })
        .expect("valid");
        assert_eq!(selection.include_mode, "all");
        assert_eq!(selection.include_tag_ids, vec![1, 2]);
        assert_eq!(selection.exclude_tag_ids, vec![5]);
    }

    #[test]
    fn validate_request_rejects_duplicate_ids() {
        let err = validate_request(&UpdateRollTagFiltersRequest {
            include_mode: "any".to_string(),
            include_tag_ids: vec![1, 1],
            exclude_tag_ids: vec![],
        })
        .expect_err("duplicate");
        assert_eq!(err.status(), axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn validate_request_rejects_unavailable_negative_id() {
        let err = validate_request(&UpdateRollTagFiltersRequest {
            include_mode: "any".to_string(),
            include_tag_ids: vec![-1],
            exclude_tag_ids: vec![],
        })
        .expect_err("negative");
        assert_eq!(err.status(), axum::http::StatusCode::UNPROCESSABLE_ENTITY);
    }
}
