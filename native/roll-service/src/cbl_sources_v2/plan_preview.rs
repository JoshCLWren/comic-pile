//! Read-only AIP-136 adoption planning and reading-graph calculations (#6504).
//!
//! Both custom methods delegate to the canonical shared handlers (the v1 routes
//! were retired by #6506). Axum cannot put a parameter and a colon action in one
//! path segment, so the family dispatcher receives `{source_id}` and preserves
//! the external `:{action}` URI contract.

use super::*;
use crate::{
    issue_identity_cbl_reading_graph_preview,
    preview_validation::{parse_path_int, validation_failed},
};
use axum::{
    body::Bytes,
    extract::rejection::PathRejection,
    response::{IntoResponse, Response},
};

/// Documentation-only adoption-plan custom method.
#[utoipa::path(
    post,
    path = "/api/v2/cblSources/{source_id}:planAdoption",
    tag = "cbl-sources",
    params(("source_id" = i32, Path, description = "Shared catalog source list id")),
    request_body = issue_identity::CblAdoptionPlanRequest,
    responses(
        (status = 200, description = "Read-only adoption plan", body = issue_identity::CblAdoptionPreviewResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source not found or not active"),
        (status = 422, description = "Invalid source id or request"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn plan_cbl_source_adoption_documentation() {}

/// Documentation-only prospective reading-graph custom method.
#[utoipa::path(
    post,
    path = "/api/v2/cblSources/{source_id}:previewReadingGraph",
    tag = "cbl-sources",
    params(("source_id" = i32, Path, description = "Shared catalog source list id")),
    request_body = issue_identity_cbl_reading_graph_preview::ReadingGraphPreviewRequest,
    responses(
        (status = 200, description = "Read-only prospective reading graph", body = issue_identity_cbl_reading_graph_preview::ReadingGraphPreview),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source or target Reading List not found"),
        (status = 422, description = "Invalid source id, request, selection or overlap answer"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn preview_cbl_source_reading_graph_documentation() {}

/// Dispatch `POST /api/v2/cblSources/{source_id}:{action}` without duplicating
/// either calculation or weakening the shared path/body validation.
pub async fn post_cbl_source_action(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    segment: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Response {
    let Path(segment) = match segment {
        Ok(path) => path,
        Err(_) => return validation_failed().into_response(),
    };
    let Some((raw_id, action)) = segment.split_once(':') else {
        return ApiError::MethodNotAllowed("Method Not Allowed".to_string()).into_response();
    };
    match action {
        "planAdoption" => plan_adoption(state, user, raw_id, body).await,
        "previewReadingGraph" => {
            issue_identity_cbl_reading_graph_preview::preview_cbl_reading_graph_handler(
                State(state),
                user,
                Ok(Path(raw_id.to_string())),
                body,
            )
            .await
            .into_response()
        }
        _ => ApiError::NotFound("Not Found".to_string()).into_response(),
    }
}

async fn plan_adoption(
    state: Arc<AppState>,
    user: AuthenticatedUser,
    raw_id: &str,
    body: Bytes,
) -> Response {
    let list_id = match parse_path_int(Ok(Path(raw_id.to_string()))) {
        Ok(value) => value,
        Err(error) => return error.into_response(),
    };
    // The shared catalog key is int4; an out-of-domain id is a missing source.
    let list_id = match i32::try_from(list_id) {
        Ok(value) => value,
        Err(_) => {
            return ApiError::NotFound(format!("CBL source list {list_id} not found or not active"))
                .into_response()
        }
    };
    let request = match serde_json::from_slice::<issue_identity::CblAdoptionPlanRequest>(&body) {
        Ok(value) => value,
        Err(_) => return validation_failed().into_response(),
    };
    issue_identity::cbl_adoption_plan(State(state), user, Path(list_id), Json(request))
        .await
        .into_response()
}
