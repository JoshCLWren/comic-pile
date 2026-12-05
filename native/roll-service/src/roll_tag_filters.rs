//! Reader-owned persistent Roll include/exclude tag constraint (#5962).
//!
//! The constraint is a candidate filter on the canonical Reading List pool, not
//! a second eligibility evaluator. These handlers only read and replace the one
//! owner-scoped setting; [`crate::roll_tag_filter_query`] applies it to the
//! already-evaluated frontiers, and the Roll consumers apply the die bound and
//! browser snoozes afterward.
pub use crate::roll_tag_filter_query::{RollTagFiltersResponse, UpdateRollTagFiltersRequest};
use crate::{
    auth::AuthenticatedUser,
    db,
    roll_tag_filter_query::{load_selection, require_visible_tags, response_for, validate_request},
    ApiError, AppState,
};
use axum::{extract::State, Json};
use std::sync::Arc;

/// GET /api/v2/roll/tagFilters
pub async fn get_tag_filters(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
) -> Result<Json<RollTagFiltersResponse>, ApiError> {
    let conn = db::checkout(&state).await?;
    let user_id = user.id();
    let selection = load_selection(&conn, user_id).await?;
    Ok(Json(response_for(&conn, user_id, selection).await?))
}

/// PATCH /api/v2/roll/tagFilters
pub async fn patch_tag_filters(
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
    path = "/api/v2/roll/tagFilters",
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
    patch,
    path = "/api/v2/roll/tagFilters",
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
pub fn patch_tag_filters_documentation() {}

/// The two v2 Roll tag-filter operations, merged into the canonical contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(get_tag_filters_documentation, patch_tag_filters_documentation),
    components(schemas(RollTagFiltersResponse, UpdateRollTagFiltersRequest))
)]
pub struct RollTagFiltersApi;
