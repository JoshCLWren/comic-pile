//! Read Next resolution for the Just Rated popup (#8337).
//!
//! `GET /api/v2/roll/read-next?rated_issue_id=…` answers one question: after
//! this exact issue was rated, which comic continues the reader's reading
//! order? The answer comes from the same canonical evaluator Roll, Queue and
//! the reading-boundary resources use
//! ([`ValidatedReadingInputs::frontier_blockers`]), so strict and loose list
//! order, holds, explicit prerequisites, durable exclusions, future release
//! dates and cyclic-component containment all decide eligibility exactly as
//! they do everywhere else. No parallel eligibility rules live here; this
//! module only chooses *which* eligible frontier continues from the rated
//! issue:
//!
//! 1. The next unread issue in the rated series, when its frontier is
//!    eligible.
//! 2. When that frontier is blocked, the earliest eligible frontier among
//!    the prerequisites blocking it (transitively), even in another series.
//!    A prerequisite is never bypassed to reach the blocked issue.
//! 3. When the rated series has no unread frontier left, the next unread
//!    entry after the rated issue in an applicable strict or loose reading
//!    list, or an explicit prerequisite target of the rated issue, resolved
//!    through the same blocker walk.
//! 4. Otherwise nothing: a finished series with no reading-order
//!    continuation omits the action instead of offering an unrelated comic.
//!
//! Roll-pool presentation filters are deliberately not eligibility here:
//! the die bound, temporary snoozes (including the automatic snooze a
//! low rating adds to its own series) and Roll tag filters decide what the
//! die can offer, not what the reader may explicitly continue to. The
//! destination opens through the existing Read Now flow, which writes
//! nothing until the reader saves a rating.

use crate::{
    auth::AuthenticatedUser,
    db, option_inputs,
    reading_constraints::ValidatedReadingInputs,
    ApiError, AppState,
};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// Why the destination is the continuation, so the popup can say when a
/// prerequisite must be read before the series the reader just rated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RollReadNextKind {
    /// The next unread issue in the rated series.
    SameSeries,
    /// An eligible prerequisite blocking the desired continuation.
    Prerequisite,
    /// The next unread entry in the applicable reading order after the
    /// rated series finished.
    ReadingList,
}

/// The one eligible comic the Just Rated popup may offer as Read Next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct RollReadNextDestination {
    /// Owning series of the destination issue.
    pub thread_id: i32,
    /// Destination issue, opened through the normal Read Now flow.
    pub issue_id: i32,
    /// Destination series title, for the action label.
    pub thread_title: String,
    /// Destination issue number as stored, for the action label.
    pub issue_number: String,
    /// Why this comic is the continuation.
    pub kind: RollReadNextKind,
}

/// Read Next answer for one rated issue. A null destination means the
/// popup omits the action: the series is finished with no reading-order
/// continuation, no eligible prerequisite exists, or the rated issue is
/// no longer read (for example after Undo), so no stale continuation is
/// offered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct RollReadNextResponse {
    /// The eligible continuation, when one exists.
    pub destination: Option<RollReadNextDestination>,
}

/// Query parameters for `GET /api/v2/roll/read-next`.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RollReadNextQuery {
    /// The exact issue the reader just rated.
    pub rated_issue_id: i32,
}

/// Resolve the Read Next destination after rating one issue.
///
/// The rated issue must be owned by the reader (the snapshot is
/// owner-scoped, so a foreign or missing issue is a 404) and currently
/// read; an unread rated issue is a stale popup after Undo and resolves
/// to no destination rather than a continuation of a rating that no
/// longer stands.
pub(crate) fn resolve_read_next(
    validated: &ValidatedReadingInputs,
    rated_issue_id: i32,
) -> Result<Option<RollReadNextDestination>, ApiError> {
    let inputs = validated.inputs();
    let rated = inputs
        .core
        .issues
        .iter()
        .find(|issue| issue.id == rated_issue_id)
        .ok_or_else(|| ApiError::NotFound("Issue not found".to_string()))?;
    if rated.status != "read" {
        return Ok(None);
    }

    let frontiers = validated.frontier_blockers().map_err(|error| {
        tracing::debug!(
            error_kind = crate::error_kind(&error),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid reading constraints".to_string())
    })?;
    let frontier_by_thread: HashMap<i32, &crate::reading_constraints::FrontierBlockers> =
        frontiers
            .iter()
            .map(|frontier| (frontier.thread_id, frontier))
            .collect();
    let excluded = crate::blocked_state::blocking_excluded_issue_ids(inputs);
    let issue_by_id: HashMap<i32, &crate::reading_inputs::ReadingIssue> = inputs
        .core
        .issues
        .iter()
        .map(|issue| (issue.id, issue))
        .collect();

    // The desired continuation, before blocker resolution.
    let next_unread = validated.next_unread_by_thread();
    let desired = if let Some(&issue_id) = next_unread.get(&rated.thread_id) {
        Some((issue_id, RollReadNextKind::SameSeries))
    } else {
        list_continuation(validated, rated_issue_id, &issue_by_id, &excluded)
            .map(|issue_id| (issue_id, RollReadNextKind::ReadingList))
            .or_else(|| {
                prerequisite_target(validated, rated_issue_id, &issue_by_id, &excluded)
                    .map(|issue_id| (issue_id, RollReadNextKind::ReadingList))
            })
    };
    let Some((desired_issue_id, desired_kind)) = desired else {
        return Ok(None);
    };

    Ok(resolve_desired(
        validated,
        desired_issue_id,
        desired_kind,
        &frontier_by_thread,
        &issue_by_id,
        &excluded,
    ))
}

/// First unread, non-excluded entry after the rated issue in each strict
/// or loose list containing it, preferring strict lists, then list id.
/// Unordered lists carry no order to continue, and a skipped rated entry
/// means the reader already opted that issue out of the list.
fn list_continuation(
    validated: &ValidatedReadingInputs,
    rated_issue_id: i32,
    issue_by_id: &HashMap<i32, &crate::reading_inputs::ReadingIssue>,
    excluded: &std::collections::BTreeSet<i32>,
) -> Option<i32> {
    let mut candidates: Vec<(u8, i32, i32)> = Vec::new();
    for list in &validated.inputs().lists {
        let mode_rank = match list.mode.as_str() {
            "strict" => 0,
            "loose" => 1,
            _ => continue,
        };
        let Some(rated_index) = list
            .entries
            .iter()
            .position(|entry| entry.issue_id == rated_issue_id && !entry.skipped)
        else {
            continue;
        };
        if let Some(entry) = list.entries[rated_index + 1..].iter().find(|entry| {
            !entry.skipped
                && !excluded.contains(&entry.issue_id)
                && issue_by_id
                    .get(&entry.issue_id)
                    .is_some_and(|issue| issue.status == "unread")
        }) {
            candidates.push((mode_rank, list.list_id, entry.issue_id));
        }
    }
    candidates.sort_unstable();
    candidates.first().map(|&(_, _, issue_id)| issue_id)
}

/// An explicit prerequisite target of the rated issue, when the rated
/// series and its lists offer no continuation. Earliest queue position
/// wins, then issue id, so the choice is deterministic.
fn prerequisite_target(
    validated: &ValidatedReadingInputs,
    rated_issue_id: i32,
    issue_by_id: &HashMap<i32, &crate::reading_inputs::ReadingIssue>,
    excluded: &std::collections::BTreeSet<i32>,
) -> Option<i32> {
    let inputs = validated.inputs();
    let queue_position: HashMap<i32, i32> = inputs
        .core
        .stored
        .iter()
        .map(|stored| (stored.thread_id, stored.queue_position))
        .collect();
    let mut targets: Vec<(i32, i32)> = inputs
        .prerequisites
        .iter()
        .filter(|prerequisite| {
            prerequisite.source_issue_id == rated_issue_id
                && matches!(prerequisite.origin.as_str(), "reader" | "unknown")
        })
        .filter_map(|prerequisite| {
            let issue = issue_by_id.get(&prerequisite.target_issue_id)?;
            (issue.status == "unread" && !excluded.contains(&issue.id)).then(|| {
                (
                    queue_position.get(&issue.thread_id).copied().unwrap_or(i32::MAX),
                    issue.id,
                )
            })
        })
        .collect();
    targets.sort_unstable();
    targets.first().map(|&(_, issue_id)| issue_id)
}

/// Turn a desired continuation into an eligible destination: the desired
/// issue's own series frontier when eligible (an earlier unread issue in
/// that series is read first), otherwise the earliest eligible frontier
/// among the prerequisites blocking that frontier, transitively.
fn resolve_desired(
    validated: &ValidatedReadingInputs,
    desired_issue_id: i32,
    desired_kind: RollReadNextKind,
    frontier_by_thread: &HashMap<i32, &crate::reading_constraints::FrontierBlockers>,
    issue_by_id: &HashMap<i32, &crate::reading_inputs::ReadingIssue>,
    excluded: &std::collections::BTreeSet<i32>,
) -> Option<RollReadNextDestination> {
    let desired = issue_by_id.get(&desired_issue_id)?;
    let frontier = frontier_by_thread.get(&desired.thread_id)?;
    if is_eligible(frontier) {
        let kind = if frontier.issue_id == desired_issue_id {
            desired_kind
        } else {
            RollReadNextKind::Prerequisite
        };
        return destination(validated, frontier.issue_id, kind);
    }

    // Walk unsatisfied prerequisite edges from the blocked frontier.
    // Every candidate is an eligible frontier, so offering it can never
    // bypass a prerequisite, hold or exclusion; branches that end at a
    // future release date or a series with no queued frontier simply
    // contribute no candidate.
    let mut visited: HashSet<i32> = HashSet::from([frontier.issue_id]);
    let mut stack: Vec<i32> = frontier
        .unsatisfied
        .iter()
        .map(|edge| edge.source_issue_id)
        .collect();
    // issue id -> (list rank, queue position, thread id) of the best
    // blocking source that led to this eligible frontier.
    let mut candidates: HashMap<i32, ((u8, usize), i32, i32)> = HashMap::new();
    while let Some(source_id) = stack.pop() {
        let Some(source) = issue_by_id.get(&source_id) else {
            continue;
        };
        if source.status == "read" || excluded.contains(&source.id) {
            continue;
        }
        let Some(source_frontier) = frontier_by_thread.get(&source.thread_id) else {
            continue;
        };
        if is_eligible(source_frontier) {
            let rank = (
                list_rank(validated, desired_issue_id, source_id),
                source_frontier.queue_position,
                source_frontier.thread_id,
            );
            candidates
                .entry(source_frontier.issue_id)
                .and_modify(|best| *best = (*best).min(rank))
                .or_insert(rank);
        } else if visited.insert(source_frontier.issue_id) {
            stack.extend(
                source_frontier
                    .unsatisfied
                    .iter()
                    .map(|edge| edge.source_issue_id),
            );
        }
    }
    let issue_id = candidates
        .into_iter()
        .min_by_key(|(issue_id, rank)| (*rank, *issue_id))
        .map(|(issue_id, _)| issue_id)?;
    destination(validated, issue_id, RollReadNextKind::Prerequisite)
}

/// A frontier the canonical evaluator leaves unblocked: no unsatisfied
/// reading-order edge and no future release date. Roll tag filters are
/// a die-pool presentation filter, not reading-order eligibility, so
/// they do not gate an explicit continuation.
fn is_eligible(frontier: &crate::reading_constraints::FrontierBlockers) -> bool {
    frontier.unsatisfied.is_empty() && frontier.release_date.is_none()
}

/// Where a blocking source sits in a strict or loose list that also
/// contains the desired issue, so multiple prerequisites resolve in
/// reading-list order before queue position. Sources outside every such
/// list rank after listed ones.
fn list_rank(
    validated: &ValidatedReadingInputs,
    desired_issue_id: i32,
    source_issue_id: i32,
) -> (u8, usize) {
    let mut best = (2u8, usize::MAX);
    for list in &validated.inputs().lists {
        let mode_rank = match list.mode.as_str() {
            "strict" => 0,
            "loose" => 1,
            _ => continue,
        };
        let desired_index = list
            .entries
            .iter()
            .position(|entry| entry.issue_id == desired_issue_id);
        let source_index = list
            .entries
            .iter()
            .position(|entry| entry.issue_id == source_issue_id);
        if let (Some(desired_index), Some(source_index)) = (desired_index, source_index) {
            if source_index < desired_index {
                best = best.min((mode_rank, source_index));
            }
        }
    }
    best
}

fn destination(
    validated: &ValidatedReadingInputs,
    issue_id: i32,
    kind: RollReadNextKind,
) -> Option<RollReadNextDestination> {
    let inputs = validated.inputs();
    let issue = inputs.core.issues.iter().find(|issue| issue.id == issue_id)?;
    let thread = inputs
        .core
        .threads
        .iter()
        .find(|thread| thread.id == issue.thread_id)?;
    Some(RollReadNextDestination {
        thread_id: thread.id,
        issue_id: issue.id,
        thread_title: thread.title.clone(),
        issue_number: issue.issue_number.clone(),
        kind,
    })
}

/// Fill in the series title and issue number of the chosen destination. The
/// compact snapshot carries neither, so this is the one extra read, for one row.
async fn name_destination(
    state: &AppState,
    user: AuthenticatedUser,
    destination: RollReadNextDestination,
) -> Result<Option<RollReadNextDestination>, ApiError> {
    let connection = db::checkout(state).await?;
    let row = db::query_one_optional(
        state,
        connection,
        "SELECT t.title, i.issue_number FROM issues i JOIN threads t ON t.id = i.thread_id
         WHERE i.id = $1 AND t.user_id = $2",
        &[&destination.issue_id, &user.id()],
    )
    .await?;
    Ok(row.map(|row| RollReadNextDestination {
        thread_title: row.get(0),
        issue_number: row.get(1),
        ..destination
    }))
}

/// Read the eligible Read Next continuation for one rated issue.
#[utoipa::path(
    get,
    path = "/api/v2/roll/read-next",
    tag = "roll",
    operation_id = "read_next",
    description = "The eligible comic that continues the reader's reading order after the named issue was rated, resolved by the canonical Reading List evaluator: the next unread issue in the same series when eligible, otherwise the earliest eligible prerequisite blocking it, otherwise the next unread entry in the applicable reading order. A null destination omits the action rather than offering an unrelated comic.",
    params(RollReadNextQuery),
    responses(
        (status = 200, description = "Eligible Read Next destination, or null when no eligible continuation exists", body = RollReadNextResponse),
        (status = 400, description = "Query string cannot be parsed (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Rated issue was not found for this reader", body = crate::ErrorBody<'static>),
        (status = 422, description = "Rated issue identifier is not positive", body = crate::ErrorBody<'static>),
        (status = 500, description = "Invalid reading constraints", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn read_next(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Query(query): Query<RollReadNextQuery>,
) -> Result<Json<RollReadNextResponse>, ApiError> {
    if query.rated_issue_id <= 0 {
        return Err(ApiError::Unprocessable(
            "Rated issue identifier must be positive".to_string(),
        ));
    }
    // Only the rated series' reading graph, without labels (#8383).
    let validated = option_inputs::compact::load_contained_around_issue(
        &state,
        user,
        query.rated_issue_id,
    )
    .await?;
    let destination = match resolve_read_next(&validated, query.rated_issue_id)? {
        Some(destination) => name_destination(&state, user, destination).await?,
        None => None,
    };
    Ok(Json(RollReadNextResponse { destination }))
}

/// The documented operation in this module, registered from its handler
/// for both the application router and the canonical OpenAPI document.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new().routes(utoipa_axum::routes!(read_next))
}

#[cfg(test)]
mod tests;
