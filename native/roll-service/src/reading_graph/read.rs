//! The owner-scoped Reading List graph read and its conditional boundary.
use super::{project, ReadingGraphResponse, ReadingGraphStatus};
use crate::{
    auth::AuthenticatedUser,
    option_inputs::{self, OptionInputs},
    roll_resources::pool_version,
    AppState,
};
use axum::{
    extract::State,
    http::HeaderMap,
    response::Response,
};
use std::sync::Arc;

pub(super) fn invalid_response(inputs: &OptionInputs) -> ReadingGraphResponse {
    ReadingGraphResponse {
        status: ReadingGraphStatus::Invalid,
        cycles: vec![],
        cyclic_issue_ids: vec![],
        affected_lists: vec![],
        affected_threads: vec![],
        repairs: vec![],
        unresolved_reference_count: inputs.unresolved.len(),
        frontier_audit: None,
    }
}

/// Read the owner-scoped Reading List graph with repair options.
#[utoipa::path(
    get,
    path = "/api/v2/reading-graph",
    tag = "reading-graph",
    operation_id = "reading_graph",
    description = "Owner-scoped projection of the complete Reading List graph. A persisted cycle is isolated to its affected Threads and Reading Lists; every cycle edge names its series, issue and stored origin. The read-only frontier audit names current unread frontiers that Reading List would offer while inert legacy or converted dependency evidence still records possible reader intent; the report is manual-review evidence only (#4198).",
    responses(
        (status = 200, description = "Graph status, cycles and safe repair options", body = ReadingGraphResponse),
        (status = 304, description = "The browser's validator still matches the reader's library version"),
        (status = 401, description = "Not authenticated"),
        (status = 500, description = "Invalid reading snapshot"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn reading_graph(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    request_headers: HeaderMap,
) -> Result<Response, crate::ApiError> {
    // The library version covers every table this graph reads, so a matching
    // If-None-Match answers 304 before the graph statement runs (#7634).
    let etag = match pool_version::conditional_for_user(
        &state,
        user.id(),
        &request_headers,
        "reading-graph-v1",
        "",
    )
    .await?
    {
        pool_version::Conditional::NotModified(response) => return Ok(response),
        pool_version::Conditional::Proceed(etag) => etag,
    };
    let body = load_graph(&state, user).await?;
    pool_version::ok_response(body, &etag)
}

/// Load and project the graph answer. Kept separate from the conditional HTTP
/// boundary so focused tests can exercise the typed response directly.
pub(super) async fn load_graph(
    state: &AppState,
    user: AuthenticatedUser,
) -> Result<ReadingGraphResponse, crate::ApiError> {
    let user_id = user.id();
    let diagnostics = option_inputs::load_frontier_diagnostics(state, user).await?;
    if !diagnostics.inputs.unresolved.is_empty() {
        return Ok(invalid_response(&diagnostics.inputs));
    }
    let validated = option_inputs::validated_contained(diagnostics.inputs)?;
    let response = project(
        validated.inputs(),
        &validated,
        Some(&diagnostics.legacy_evidence),
    );
    if response.status != ReadingGraphStatus::Ok {
        tracing::warn!(
            user_id = user_id,
            status = response.status.as_str(),
            cycle_count = response.cycles.len(),
            affected_lists = response.affected_lists.len(),
            affected_threads = response.affected_threads.len(),
            unresolved_reference_count = response.unresolved_reference_count,
            "reading_graph reports recoverable problem"
        );
    }
    Ok(response)
}

