//! Stateless CBL source comparison and owned Reading List candidates (#5713).
//!
//! `POST /api/v2/cblSources:compare` ranks the shared catalog against supplied
//! Comic Vine issue ids, and `GET /api/v2/readingLists/{list_id}/cblCandidates`
//! ranks it against one reader-owned list. Both are read-only: comparison never
//! writes Roll state and never gates Roll eligibility.

use crate::{auth::AuthenticatedUser, db, issue_identity, AppState};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Debug, Deserialize)]
pub struct CompareCblSourcesQuery {
    pub limit: Option<String>,
}

/// `POST /api/v2/cblSources:compare` — AIP-136 stateless bulk ranking.
///
/// The operation reads only the shared catalog and the supplied Comic Vine
/// issue ids. It never writes Roll state, so comparison can inform a reader
/// without gating or changing Roll eligibility.
pub async fn compare_cbl_sources(
    _user: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
    Query(query): Query<CompareCblSourcesQuery>,
    Json(payload): Json<issue_identity::CblSourceComparisonRequest>,
) -> Result<Json<issue_identity::CblSourceComparisonResponse>, issue_identity::IdentityError> {
    let limit = issue_identity::parse_comparison_limit(query.limit.as_deref())?;
    let input_ids = issue_identity::validate_comparison_payload(payload.comicvine_issue_ids)
        .map_err(issue_identity::IdentityError::Validation)?;
    if input_ids.is_empty() {
        return Ok(Json(issue_identity::CblSourceComparisonResponse {
            comicvine_issue_ids: vec![],
            input_total: 0,
            candidates_total: 0,
            candidates: vec![],
        }));
    }
    let conn = db::checkout(&state).await?;
    Ok(Json(
        issue_identity::compute_source_comparison(&conn, &input_ids, limit).await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct ReadingListCblCandidatesQuery {
    pub limit: Option<String>,
}

/// `GET /api/v2/readingLists/{list_id}/cblCandidates` — AIP-132 bounded
/// collection of ranked candidates for one reader-owned Reading List.
///
/// A missing or foreign list returns 404 rather than exposing another
/// account's identities.
pub async fn get_reading_list_cbl_candidates(
    auth: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
    Path(list_id): Path<i32>,
    Query(query): Query<ReadingListCblCandidatesQuery>,
) -> Result<Json<issue_identity::CblReadingListCandidatesResponse>, issue_identity::IdentityError> {
    let limit = issue_identity::parse_comparison_limit(query.limit.as_deref())?;
    let conn = db::checkout(&state).await?;
    Ok(Json(
        issue_identity::load_reading_list_candidates(&conn, auth.id(), list_id, limit).await?,
    ))
}

/// Documentation-only AIP-136 comparison custom method.
#[utoipa::path(
    post,
    path = "/api/v2/cblSources:compare",
    tag = "cbl-sources",
    params(
        ("limit" = Option<String>, Query, description = "Bounded candidate limit (1-100, default 50)")
    ),
    request_body = issue_identity::CblSourceComparisonRequest,
    responses(
        (status = 200, description = "Ranked shared CBL sources", body = issue_identity::CblSourceComparisonResponse),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid comparison payload or limit"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn compare_cbl_sources_documentation() {}

/// Documentation-only AIP-132 owned candidate collection.
#[utoipa::path(
    get,
    path = "/api/v2/readingLists/{list_id}/cblCandidates",
    tag = "cbl-sources",
    params(
        ("list_id" = i32, Path, description = "Owned Reading List id"),
        ("limit" = Option<String>, Query, description = "Bounded candidate limit (1-100, default 50)")
    ),
    responses(
        (status = 200, description = "Owned Reading List identities and ranked candidates", body = issue_identity::CblReadingListCandidatesResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found or not owned"),
        (status = 422, description = "Invalid limit"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn get_reading_list_cbl_candidates_documentation() {}
