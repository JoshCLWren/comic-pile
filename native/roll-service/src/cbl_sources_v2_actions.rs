//! AIP-136 custom-method handlers and OpenAPI docs for the canonical
//! `cblSources` collection (#5714).

use crate::{
    auth::AuthenticatedUser, issue_identity, issue_identity_cbl_reading_graph_preview,
    ApiError, AppState,
};
use axum::{
    body::Bytes,
    extract::{rejection::PathRejection, Path, State},
    response::{IntoResponse, Response},
    Json,
};
use std::sync::Arc;

/// Documentation-only read-only adoption preview singleton.
#[utoipa::path(
    get,
    path = "/api/v2/cblSources/{source_id}/adoptionPreview",
    tag = "cbl-sources",
    params(
        ("source_id" = i32, Path, description = "Shared catalog source list id")
    ),
    responses(
        (status = 200, description = "Adoption preview for the active CBL list", body = crate::issue_identity::CblAdoptionPreviewResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source not found"),
        (status = 422, description = "Invalid source id"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_cbl_source_adoption_preview_documentation() {}

/// Documentation-only AIP-136 adoption plan calculation.
#[utoipa::path(
    post,
    path = "/api/v2/cblSources/{source_id}:planAdoption",
    tag = "cbl-sources",
    params(
        ("source_id" = i32, Path, description = "Shared catalog source list id")
    ),
    request_body = crate::issue_identity::CblAdoptionPlanRequest,
    responses(
        (status = 200, description = "Adoption plan for the active CBL list", body = crate::issue_identity::CblAdoptionPreviewResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source not found"),
        (status = 422, description = "Invalid request"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn plan_cbl_source_adoption_documentation() {}

/// Documentation-only AIP-136 reading-graph preview calculation.
#[utoipa::path(
    post,
    path = "/api/v2/cblSources/{source_id}:previewReadingGraph",
    tag = "cbl-sources",
    params(
        ("source_id" = i32, Path, description = "Shared catalog source list id")
    ),
    request_body = crate::issue_identity_cbl_reading_graph_preview::ReadingGraphPreviewRequest,
    responses(
        (status = 200, description = "Prospective reading graph preview", body = crate::issue_identity_cbl_reading_graph_preview::ReadingGraphPreview),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Source not found"),
        (status = 422, description = "Invalid request"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn preview_cbl_source_reading_graph_documentation() {}

/// Dispatch `POST /api/v2/cblSources/{source_id}:{action}` custom methods.
///
/// axum/matchit cannot express a `{source_id}:action` segment, so this handler
/// is mounted on `/api/v2/cblSources/{source_id}` and dispatches on the colon
/// suffix, mirroring the v1 thread-action dispatcher.
pub async fn post_cbl_source_v2_action(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    segment: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Response {
    use axum::extract::Path;
    let Path(segment) = match segment {
        Ok(path) => path,
        Err(_) => return ApiError::Unprocessable("Validation failed".to_string()).into_response(),
    };
    match segment.split_once(':') {
        Some((raw_id, "planAdoption")) => {
            let list_id: i32 = match raw_id.trim().parse() {
                Ok(value) => value,
                Err(_) => {
                    return ApiError::Unprocessable("Validation failed".to_string()).into_response()
                }
            };
            let request: crate::issue_identity::CblAdoptionPlanRequest =
                match serde_json::from_slice(&body) {
                    Ok(value) => value,
                    Err(_) => {
                        return ApiError::Unprocessable("Validation failed".to_string())
                            .into_response()
                    }
                };
            match crate::issue_identity::cbl_adoption_plan(
                State(state),
                user,
                Path(list_id),
                Json(request),
            )
            .await
            {
                Ok(json) => json.into_response(),
                Err(error) => error.into_response(),
            }
        }
        Some((raw_id, "previewReadingGraph")) => {
            crate::issue_identity_cbl_reading_graph_preview::preview_cbl_reading_graph_handler(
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
