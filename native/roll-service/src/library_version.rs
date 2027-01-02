//! The one reader library version that device caches check (#8403).
//!
//! It is the Roll pool version (#7501) plus the reader's snooze writes, both
//! kept by database triggers, so every write that can change a library, queue,
//! reading-list, creator or comic-wall read moves it. A device asks once on app
//! open and reloads only when the answer moved.
use crate::{auth::VerifiedAccessClaims, roll_resources::pool_version, ApiError, AppState};
use axum::{extract::State, Json};
use serde::Serialize;
use std::sync::Arc;
use utoipa_axum::router::OpenApiRouter;

/// The freshness key for one reader's cached library reads.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LibraryVersionResponse {
    /// Grows on every write that can change a library read, by this reader,
    /// another of their devices, a sync, an import or a hand data fix.
    pub version: i64,
    /// Release day (America/Chicago) that release-dated reads use. It changes
    /// with no write, so a cache must reload when either field changed.
    pub as_of: String,
}

pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new().routes(utoipa_axum::routes!(get_library_version))
}

#[utoipa::path(
    get,
    path = "/api/v2/libraryVersion",
    tag = "libraryVersion",
    operation_id = "get_library_version",
    description = "Return the authenticated reader's library version and release day in one small statement, without loading the library. Cached library, queue, reading-list, creator and comic-wall data is current while both are unchanged.",
    responses(
        (status = 200, description = "Current library version", body = LibraryVersionResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn get_library_version(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
) -> Result<Json<LibraryVersionResponse>, ApiError> {
    // The same statement validates the token, so this is the only database
    // round trip.
    let (version, as_of) = pool_version::reader_library_version(&state, &claims).await?;
    Ok(Json(LibraryVersionResponse { version, as_of }))
}
