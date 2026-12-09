//! Compare custom method for the canonical v2 CBL source collection (#6499).

use super::*;

/// `POST /api/v2/cblSources:compare` — AIP-136 stateless collection custom
/// method. Reuses the shared v1 comparison implementation so the ranking,
/// validation and wire response stay identical.
pub async fn compare_cbl_sources(
    _user: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
    Query(params): Query<issue_identity::CompareQueryParams>,
    Json(payload): Json<issue_identity::CblSourceComparisonRequest>,
) -> Result<Json<issue_identity::CblSourceComparisonResponse>, issue_identity::IdentityError> {
    let response =
        issue_identity::compare_cbl_sources_shared(state, params, payload).await?;
    Ok(Json(response))
}

/// Documentation-only compare custom method.
#[utoipa::path(
    post,
    path = "/api/v2/cblSources:compare",
    tag = "cbl-sources",
    params(
        ("limit" = Option<String>, Query, description = "Maximum ranked candidates, 1-100 (default 50)")
    ),
    request_body = issue_identity::CblSourceComparisonRequest,
    responses(
        (status = 200, description = "Ranked coverage comparison", body = issue_identity::CblSourceComparisonResponse),
        (status = 422, description = "Request or query failed validation"),
        (status = 401, description = "Not authenticated"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn compare_cbl_sources_v2_documentation() {}
