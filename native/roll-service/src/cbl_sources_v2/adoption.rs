//! Canonical v2 CBL adoption preview / planning / reading-graph preview (#5714).
//!
//! These are read-only, repeatable calculations over one shared CBL source.
//! They never mutate lists, reading history, the graph, or exclusions. The
//! durable write remains the v2 reading-list adoption-commit resource.
//!
//! axum/matchit rejects a `{source_id}:{action}` path segment ("Only one
//! parameter is allowed per path segment"), so the two AIP-136 custom methods
//! share the resource POST route and are dispatched on the colon suffix, the
//! same pattern used by `POST /api/v2/threads/{thread_id}:reactivate`.

use crate::{
    auth::AuthenticatedUser,
    issue_identity::{
        adoption_preview_for, CblAdoptionPlanRequest, CblAdoptionPreviewResponse, IdentityError,
    },
    issue_identity_cbl_reading_graph_preview::{
        preview_cbl_reading_graph_handler, PreviewError, ReadingGraphPreview,
        ReadingGraphPreviewRequest,
    },
    preview_validation::parse_path_int,
    ApiError, AppState,
};
use axum::{
    body::Bytes,
    extract::{rejection::PathRejection, Path, State},
    response::{IntoResponse, Json, Response},
};
use std::sync::Arc;

fn parse_source_id(source_id: Result<Path<String>, PathRejection>) -> Result<i32, IdentityError> {
    let source_id = parse_path_int(source_id)?;
    i32::try_from(source_id).map_err(|_| {
        ApiError::NotFound(format!(
            "CBL source list {source_id} not found or not active"
        ))
        .into()
    })
}

/// Dispatch `POST /api/v2/cblSources/{source_id}:{action}` operations.
///
/// Unknown actions (and a bare `POST /api/v2/cblSources/{source_id}`) are a
/// JSON 404, exactly like any other unrouted path.
pub async fn post_cbl_source_v2_action(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    segment: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Response {
    let Path(segment) = match segment {
        Ok(path) => path,
        Err(_) => return ApiError::Unprocessable("Validation failed".into()).into_response(),
    };
    match segment.split_once(':') {
        Some((raw_id, "planAdoption")) => {
            plan_adoption(State(state), user, Ok(Path(raw_id.to_string())), body)
                .await
                .into_response()
        }
        Some((raw_id, "previewReadingGraph")) => {
            preview_reading_graph(State(state), user, Ok(Path(raw_id.to_string())), body)
                .await
                .into_response()
        }
        _ => ApiError::NotFound("Not Found".to_string()).into_response(),
    }
}

/// `GET /api/v2/cblSources/{source_id}/adoptionPreview` — read-only singleton.
pub async fn get_adoption_preview(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    source_id: Result<Path<String>, PathRejection>,
) -> Result<Json<CblAdoptionPreviewResponse>, IdentityError> {
    let source_id = parse_source_id(source_id)?;
    let empty = std::collections::HashMap::new();
    adoption_preview_for(&state, user.id(), source_id, &empty, &empty)
        .await
        .map(Json)
}

/// `POST /api/v2/cblSources/{source_id}:planAdoption` — stateless calculation.
pub async fn plan_adoption(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    source_id: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Result<Json<CblAdoptionPreviewResponse>, IdentityError> {
    let source_id = parse_source_id(source_id)?;
    let request: CblAdoptionPlanRequest = serde_json::from_slice(&body)
        .map_err(|_| ApiError::Unprocessable("Validation failed".to_string()))?;
    adoption_preview_for(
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
