//! Session resolution for write paths.
//!
//! The bootstrap GET stays strictly read-only (#4490). A write that cannot
//! proceed without a session resolves the same current session and initializes
//! one only when the reader has none, without a client-side
//! session-initialization request (#6497).

use crate::{
    auth::AuthenticatedUser,
    reading_session::{self, SessionBootstrap, SessionPolicy},
    ApiError, AppState,
};

/// Resolve the current session for a write path, initializing one when the
/// reader has none.
pub async fn resolve_or_initialize(
    state: &AppState,
    user: AuthenticatedUser,
    timezone: Option<&str>,
    policy: SessionPolicy,
) -> Result<SessionBootstrap, ApiError> {
    match reading_session::bootstrap(state, user, timezone, policy).await {
        Err(ApiError::NotFound(_)) => {
            reading_session::initialize(state, user, timezone, policy).await
        }
        result => result,
    }
}
