//! Project diagnostics only on a cache miss.
use super::{invalid_response, project, ReadingGraphResponse, ReadingGraphStatus};
use crate::{auth::AuthenticatedUser, option_inputs, ApiError, AppState};
use axum::Json;

pub(super) async fn load_graph(
    state: &AppState,
    user: AuthenticatedUser,
) -> Result<Json<ReadingGraphResponse>, ApiError> {
    let diagnostics = option_inputs::load_frontier_diagnostics(state, user).await?;
    if !diagnostics.inputs.unresolved.is_empty() {
        return Ok(Json(invalid_response(&diagnostics.inputs)));
    }
    let validated = option_inputs::validated_contained(diagnostics.inputs)?;
    let response = project(
        validated.inputs(),
        &validated,
        Some(&diagnostics.legacy_evidence),
    );
    if response.status != ReadingGraphStatus::Ok {
        tracing::warn!(
            user_id = user.id(),
            status = response.status.as_str(),
            cycle_count = response.cycles.len(),
            affected_lists = response.affected_lists.len(),
            affected_threads = response.affected_threads.len(),
            unresolved_reference_count = response.unresolved_reference_count,
            "reading_graph reports recoverable problem"
        );
    }
    Ok(Json(response))
}
