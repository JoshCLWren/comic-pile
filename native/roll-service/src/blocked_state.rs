//! One derived `threads.is_blocked` answer, from the canonical evaluator.
//!
//! A flat SQL prerequisite join is not equivalent to eligibility: collection
//! exclusions and Threads removed from the queue are contracted by
//! `excluded_bypass`, so `A -> removed -> B` still blocks B on A, while a
//! removed prerequisite with nothing upstream no longer blocks.

use crate::{
    auth::AuthenticatedUser, db, option_inputs, reading_constraints::ValidatedReadingInputs,
    ApiError,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use tokio_postgres::Transaction;

/// Owner issue ids that the blocking evaluator treats as excluded.
///
/// The durable collection exclusions in `inputs.excluded_issue_ids` stay the
/// only exclusions other readers of the shared inputs see (for example the
/// Reading List abandonment scope). A Thread removed from the queue is not a
/// source of reading order while it is out, so the blocking calculation adds
/// its unread issues and the one evaluator contracts them through
/// `excluded_bypass`. Restoring the Thread drops this derivation and the
/// original stored rules apply again (#7755).
pub(crate) fn blocking_excluded_issue_ids(inputs: &option_inputs::OptionInputs) -> BTreeSet<i32> {
    let removed_threads: HashSet<i32> = inputs
        .core
        .threads
        .iter()
        .filter(|thread| thread.status == "excluded")
        .map(|thread| thread.id)
        .collect();
    let mut excluded = inputs.excluded_issue_ids.clone();
    excluded.extend(
        inputs
            .core
            .issues
            .iter()
            .filter(|issue| issue.status != "read" && removed_threads.contains(&issue.thread_id))
            .map(|issue| issue.id),
    );
    excluded
}

/// Canonical blocked Thread ids for one owner, read inside the caller's
/// transaction. This is the frontier answer of the same evaluator the Queue,
/// Roll and Reading Boundary read paths use.
async fn canonical_blocked_thread_ids(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<Vec<i32>, ApiError> {
    let user = AuthenticatedUser::from_id(user_id);
    let validated =
        option_inputs::compact::load_contained_in_transaction(tx, user).await?;
    blocked_thread_ids(&validated)
}

fn validate_blocking_inputs(
    inputs: option_inputs::OptionInputs,
) -> Result<ValidatedReadingInputs, ApiError> {
    let names: BTreeMap<i32, String> = inputs
        .lists
        .iter()
        .map(|list| (list.list_id, list.name.clone()))
        .collect();
    // A historical cycle must not make every read-state write fail; contain it
    // exactly as the Queue read path does and mark only its own Threads.
    match ValidatedReadingInputs::new(inputs.clone(), &names) {
        Ok(validated) => Ok(validated),
        Err(crate::reading_constraints::ValidationError::Cycle { .. }) => {
            ValidatedReadingInputs::contained(inputs, &names).map_err(|_| {
                ApiError::Internal("Reading constraint containment failed".to_string())
            })
        }
        Err(error) => Err(crate::reading_graph::cycle_conflict(error, &inputs)),
    }
}

/// The evaluator's blocked Thread set for one validated snapshot.
///
/// Every active Thread whose next unread frontier still has an unsatisfied
/// contracted edge is blocked, whether or not it currently holds a queue
/// position. A contained cyclic Thread is blocked even though it has no healthy
/// frontier. Shared by every `is_blocked` refresh so the stored flag cannot
/// disagree with eligibility.
pub(crate) fn blocked_thread_ids(validated: &ValidatedReadingInputs) -> Result<Vec<i32>, ApiError> {
    let blocked_targets: HashSet<i32> = validated
        .unsatisfied_edges()
        .map_err(|error| crate::reading_graph::cycle_conflict(error, validated.inputs()))?
        .into_iter()
        .map(|edge| edge.target_issue_id)
        .collect();
    let next_unread = validated.next_unread_by_thread();
    let mut blocked: Vec<i32> = validated
        .inputs()
        .core
        .threads
        .iter()
        .filter(|thread| thread.status == "active")
        .filter(|thread| {
            next_unread
                .get(&thread.id)
                .is_some_and(|issue| blocked_targets.contains(issue))
        })
        .map(|thread| thread.id)
        .collect();
    blocked.extend(validated.affected_thread_ids().iter().copied());
    Ok(blocked)
}


/// Placement loaded the graph after the issue write, but before its thread's
/// tracking update. Project the exact fields returned by that UPDATE before
/// applying the same strict-then-contained blocking validation as a fresh read.
/// Queue positions can also move; neither validation nor blockers use them.
pub(crate) fn placement_blockers(
    mut inputs: option_inputs::OptionInputs,
    thread_id: i32,
    updated: &tokio_postgres::Row,
) -> Result<ValidatedReadingInputs, ApiError> {
    if let Some(thread) = inputs.core.threads.iter_mut().find(|t| t.id == thread_id) {
        thread.status = updated.try_get(0).map_err(db::query_error)?;
    }
    if let Some(stored) = inputs.core.stored.iter_mut().find(|t| t.thread_id == thread_id) {
        stored.next_issue_id = updated.try_get(1).map_err(db::query_error)?;
    }
    validate_blocking_inputs(inputs)
}

/// Write the evaluator's blocked answer to the persisted derived
/// `threads.is_blocked` flag for one owner.
///
/// `is_blocked` is denormalized issue-read state, so every writer that changes
/// read state or queue membership refreshes it in the same transaction. Rows
/// that are not active are never blocked, so a removed or completed Thread
/// cannot keep a stale true flag.
pub(crate) async fn refresh_blocked_from(
    tx: &Transaction<'_>,
    user_id: i32,
    validated: &ValidatedReadingInputs,
) -> Result<(), ApiError> {
    write_blocked_threads(tx, user_id, &blocked_thread_ids(validated)?).await
}

async fn write_blocked_threads(
    tx: &Transaction<'_>,
    user_id: i32,
    blocked: &[i32],
) -> Result<(), ApiError> {
    let mut blocked = blocked.to_vec();
    blocked.sort_unstable();
    blocked.dedup();
    // `id = ANY($2)` is false for an empty array, so this blocks exactly the
    // canonical set and clears every other stale flag in one owner-scoped write.
    tx.execute(
        "UPDATE threads t
         SET is_blocked = (t.status = 'active' AND t.id = ANY($2::int[]))
         WHERE t.user_id = $1
           AND t.is_blocked IS DISTINCT FROM (t.status = 'active' AND t.id = ANY($2::int[]))",
        &[&user_id, &blocked],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Refresh the persisted derived `threads.is_blocked` flag for one owner.
///
/// Loads the blocking snapshot once, contains any historical cycle, and
/// writes the evaluator's answer. Callers that already hold a validated
/// snapshot use [`refresh_blocked_from`] instead.
pub(crate) async fn refresh_blocked_threads(
    tx: &Transaction<'_>,
    user_id: i32,
) -> Result<(), ApiError> {
    let blocked = canonical_blocked_thread_ids(tx, user_id).await?;
    write_blocked_threads(tx, user_id, &blocked).await
}

/// Refresh the flags and return the eligible Thread ids from the same load.
///
/// For writers whose response also needs eligibility. It reads the full
/// snapshot, because eligibility depends on release dates and the blocked
/// answer alone does not.
pub(crate) async fn refresh_blocked_and_eligible(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<HashSet<i32>, ApiError> {
    let validated = option_inputs::load_validated_contained_in_transaction(tx, user).await?;
    refresh_blocked_from(tx, user.id(), &validated).await?;
    crate::queue::evaluated_eligible_ids(&validated)
}
