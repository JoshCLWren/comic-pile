//! Handler for the read-only CBL adoption preview.
//!
//! The v1 route `GET /api/v1/issue-identity/cbl/{list_id}/adoption-preview` was
//! retired by #6506 (404 tombstone in `retired_aliases` + the Vercel ingress).
//! The canonical operation is
//! `GET /api/v2/cblSources/{source_id}/adoptionPreview` (#6503), which mounts
//! this handler. It computes the `adoption-plan` calculation with empty
//! `series_decisions` / `entry_decisions` (the former Python
//! `preview_cbl_adoption` semantics) by delegating to the same reconcile + plan
//! code as `:planAdoption` (canonical resolution, collection-exclusion guard,
//! read status, duplicate identity) instead of carrying a second, weaker copy.
//! Read-only: it never mutates list membership, read state, or overlap answers.

use crate::{
    auth::AuthenticatedUser,
    issue_identity::{adoption_preview_for, CblAdoptionPreviewResponse, IdentityError},
    preview_validation::parse_path_int,
    ApiError, AppState,
};
use axum::{
    extract::{rejection::PathRejection, Path, State},
    Json,
};
use std::{collections::HashMap, sync::Arc};

/// Mounted handler for `GET /api/v2/cblSources/{source_id}/adoptionPreview`.
pub async fn api_cbl_adoption_preview_handler(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    list_id: Result<Path<String>, PathRejection>,
) -> Result<Json<CblAdoptionPreviewResponse>, IdentityError> {
    let list_id = parse_path_int(list_id)?;
    // `cbl_source_lists.id` is an int4 column: an id outside that domain cannot
    // match a row, so it is the same 404 as a missing/inactive list.
    let list_id = i32::try_from(list_id).map_err(|_| {
        ApiError::NotFound(format!("CBL source list {list_id} not found or not active"))
    })?;
    let empty = HashMap::new();
    adoption_preview_for(&state, user.id(), list_id, &empty, &empty)
        .await
        .map(Json)
}
