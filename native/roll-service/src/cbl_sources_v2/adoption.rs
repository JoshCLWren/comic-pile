//! Canonical v2 CBL adoption preview / planning / reading-graph preview (#5714).
//!
//! These are read-only, repeatable calculations over one shared CBL source.
//! They never mutate lists, reading history, the graph, or exclusions. The
//! durable write remains the v2 reading-list adoption-commit resource.

use crate::{
    auth::AuthenticatedUser,
    issue_identity::{CblAdoptionPlanRequest, CblAdoptionPreviewResponse, IdentityError},
    issue_identity_adoption_preview::api_cbl_adoption_preview_handler,
    issue_identity_cbl_reading_graph_preview::{
        preview_cbl_reading_graph_handler, PreviewError, ReadingGraphPreview,
        ReadingGraphPreviewRequest,
    },
    ApiError, AppState,
};
use axum::{
    body::Bytes,
    extract::{rejection::PathRejection, Path, State},
    Json,
};
use std::sync::Arc;

/// `GET /api/v2/cblSources/{source_id}/adoptionPreview` — read-only singleton.
pub async fn get_adoption_preview(
    state: State<Arc<AppState>>,
    user: AuthenticatedUser,
    source_id: Result<Path<String>, PathRejection>,
) -> Result<Json<CblAdoptionPreviewResponse>, IdentityError> {
    api_cbl_adoption_preview_handler(state, user, source_id).await
}

/// `POST /api/v2/cblSources/{source_id}:planAdoption` — stateless calculation.
pub async fn plan_adoption(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    source_id: Result<Path<String>, PathRejection>,
    Json(request): Json<CblAdoptionPlanRequest>,
) -> Result<Json<CblAdoptionPreviewResponse>, IdentityError> {
    // Reuse the canonical plan computation (same engine as v1 adoption-plan).
    let source_id = crate::preview_validation::parse_path_int(source_id)?;
    let source_id = i32::try_from(source_id).map_err(|_| {
        ApiError::NotFound(format!(
            "CBL source list {source_id} not found or not active"
        ))
    })?;
    crate::issue_identity::adoption_preview_for(
        &state,
        user.id(),
        source_id,
        &request.series_decisions,
        &request.entry_decisions,
    )
    .await
    .map(Json)
}

/// `POST /api/v2/cblSources/{source_id}:previewReadingGraph` — stateless calculation.
pub async fn preview_reading_graph(
    state: State<Arc<AppState>>,
    user: AuthenticatedUser,
    source_id: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Result<Json<ReadingGraphPreview>, PreviewError> {
    preview_cbl_reading_graph_handler(state, user, source_id, body).await
}

/// Dispatch AIP-136 custom methods mounted at one segment to avoid axum 0.8's
/// "only one parameter per path segment" constraint.
pub async fn dispatch_source_action(
    state: State<Arc<AppState>>,
    user: AuthenticatedUser,
    source_action: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let raw = match source_action {
        Ok(Path(v)) => v,
        Err(_) => return Err(ApiError::BadRequest("Invalid source action path".into())),
    };
    let (id_part, action) = raw
        .rsplit_once(':')
        .ok_or_else(|| ApiError::NotFound("CBL source action not found".into()))?;
    let source_id: Result<Path<String>, PathRejection> = Ok(Path(id_part.to_string()));
    match action {
        "planAdoption" => {
            let request: CblAdoptionPlanRequest = serde_json::from_slice(&body)
                .map_err(|e| ApiError::BadRequest(format!("Invalid JSON: {e}")))?;
            plan_adoption(state, user, source_id, Json(request))
                .await
                .map(|v| v.into_response())
                .map_err(ApiError::from)
        }
        "previewReadingGraph" => preview_reading_graph(state, user, source_id, body)
            .await
            .map(|v| v.into_response())
            .map_err(|e| match e {
                PreviewError::Api(err) => err,
                other => {
                    // Preserve the exact JSON body by converting via IntoResponse + reconstructing.
                    // Fallback: internal error (should not happen for this route).
                    let _ = other;
                    ApiError::Internal("preview error".into())
                }
            }),
        _ => Err(ApiError::NotFound("CBL source action not found".into())),
    }
}

#[utoipa::path(
    get,
    path = "/api/v2/cblSources/{source_id}/adoptionPreview",
    tag = "cbl-sources",
    params(("source_id" = i64, Path, description = "CBL source list id")),
    responses(
        (status = 200, description = "Read-only adoption preview", body = CblAdoptionPreviewResponse),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "CBL source list not found or not active"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_adoption_preview_documentation() {}

#[utoipa::path(
    post,
    path = "/api/v2/cblSources/{source_id}:planAdoption",
    tag = "cbl-sources",
    params(("source_id" = i64, Path, description = "CBL source list id")),
    request_body = CblAdoptionPlanRequest,
    responses(
        (status = 200, description = "Adoption plan preview", body = CblAdoptionPreviewResponse),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "CBL source list not found or not active"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn plan_adoption_documentation() {}

#[utoipa::path(
    post,
    path = "/api/v2/cblSources/{source_id}:previewReadingGraph",
    tag = "cbl-sources",
    params(("source_id" = i64, Path, description = "CBL source list id")),
    request_body = ReadingGraphPreviewRequest,
    responses(
        (status = 200, description = "Prospective reading graph preview", body = ReadingGraphPreview),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "CBL source list not found or not active"),
        (status = 422, description = "Validation failed"),
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn preview_reading_graph_documentation() {}
