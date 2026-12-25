//! Guard destructive changes that can add inferred ordering edges.
use crate::{
    auth::AuthenticatedUser,
    option_inputs::{self, OptionInputs},
    reading_constraints::ValidatedReadingInputs,
    ApiError,
};
use tokio_postgres::Transaction;

pub(crate) mod shared_catalog;

pub(crate) fn reject_new_cycles(
    before: &ValidatedReadingInputs,
    after: &ValidatedReadingInputs,
) -> Result<(), ApiError> {
    reject_cycles_new_since(before.graph_problem(), after)
}

/// Reject an ordering problem in `after` that `before_problem` does not have.
/// `None` means the library had no problem before the change.
fn reject_cycles_new_since(
    before_problem: Option<&crate::reading_constraints::GraphProblem>,
    after: &ValidatedReadingInputs,
) -> Result<(), ApiError> {
    let Some(after_problem) = after.graph_problem() else {
        return Ok(());
    };
    if after_problem.analysis_truncated || before_problem.is_some_and(|p| p.analysis_truncated) {
        return Err(ApiError::Conflict(
            "Could not verify that removing this order would leave the reading graph safe. Nothing was changed.".into(),
        ));
    }
    let new_pair = after_problem.cyclic_edge_pairs.iter().find(|&&pair| {
        before_problem.is_none_or(|problem| !problem.cyclic_edge_pairs.contains(&pair))
    });
    if let Some(&(source, target)) = new_pair {
        if let Some(cycle) = after_problem.cycles.iter().find(|cycle| {
            cycle
                .edges
                .iter()
                .any(|e| e.source_issue_id == source && e.target_issue_id == target)
        }) {
            return Err(super::cycle_conflict(
                crate::reading_constraints::ValidationError::Cycle {
                    message: cycle.message.clone(),
                    edges: cycle.edges.clone(),
                },
                after.inputs(),
            ));
        }
        let label = |id| {
            after
                .inputs()
                .core
                .issues
                .iter()
                .find(|issue| issue.id == id)
                .and_then(|issue| {
                    after
                        .inputs()
                        .core
                        .threads
                        .iter()
                        .find(|t| t.id == issue.thread_id)
                        .map(|thread| format!("{} #{}", thread.title, issue.issue_number))
                })
                .unwrap_or_else(|| format!("Issue {id}"))
        };
        return Err(ApiError::Conflict(format!(
            "Reading constraint cycle involving {} and {}. Keep this order or revise the conflicting prerequisite before retrying. Nothing was changed.",
            label(source), label(target)
        )));
    }
    Ok(())
}

/// The owner's list, entries and overlaps are one snapshot object. Cascading
/// list deletion removes those and non-executing provenance/link records;
/// it does not change Issues, dependencies, exclusions or any other list.
pub(crate) async fn delete_list(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    list_id: i32,
) -> Result<u64, ApiError> {
    let before = option_inputs::load_inputs_in_transaction(tx, user).await?;
    if !before.lists.iter().any(|list| list.list_id == list_id) {
        return Ok(0);
    }
    let mut projected = before.clone();
    projected.lists.retain(|list| list.list_id != list_id);
    if !projected.unresolved.is_empty() {
        // Deleting the list also deletes its dangling entries. A missing
        // reference anywhere else still fails validation below.
        let entry_ids: Vec<i32> = tx
            .query(
                "SELECT id FROM custom_cbl_entries WHERE list_id = $1",
                &[&list_id],
            )
            .await
            .map_err(crate::db::query_error)?
            .iter()
            .map(|row| row.get(0))
            .collect();
        projected.unresolved.retain(|reference| {
            reference.kind != "list_entry" || !entry_ids.contains(&reference.object_id)
        });
    }
    let after = option_inputs::validated_contained(projected)?;
    if after.graph_problem().is_some() {
        if !before.unresolved.is_empty() {
            // The order before this delete cannot be evaluated, so nothing
            // proves that the remaining cycle is an old one.
            return Err(ApiError::Conflict(
                "Could not verify that removing this order would leave the reading graph safe. Nothing was changed.".into(),
            ));
        }
        reject_new_cycles(&option_inputs::validated_contained(before)?, &after)?;
    }
    let count = tx
        .execute(
            "DELETE FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(crate::db::query_error)?;
    if count != 0 {
        crate::issue_service::refresh_blocked_from(tx, user.id(), &after).await?;
    }
    Ok(count)
}

/// Issue-identity mappings only contribute graph edges indirectly through exact
/// volume exclusions. Avoid loading the graph when this owner has none.
pub(crate) async fn before_issue_identity_change(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
) -> Result<Option<OptionInputs>, ApiError> {
    let relevant: bool = tx
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM collection_exclusions
         WHERE user_id = $1 AND external_volume_id IS NOT NULL)",
            &[&user.id()],
        )
        .await
        .map_err(crate::db::query_error)?
        .get(0);
    if relevant {
        return option_inputs::load_inputs_in_transaction(tx, user)
            .await
            .map(Some);
    }
    Ok(None)
}

/// Check the owner's actual uncommitted projection after a mapping/import.
/// Existing unrelated cycles may remain; an unknown change must fail closed.
/// The accepted projection also refreshes the stored blocked flags.
pub(crate) async fn validate_transition(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    before: Option<OptionInputs>,
) -> Result<(), ApiError> {
    let Some(before) = before else { return Ok(()) };
    let after = option_inputs::load_validated_contained_in_transaction(tx, user).await?;
    if after.graph_problem().is_some() {
        reject_new_cycles(&option_inputs::validated_contained(before)?, &after)?;
    }
    crate::issue_service::refresh_blocked_from(tx, user.id(), &after).await
}

/// Check a change for a caller that may skip the before load (#7800).
///
/// The caller passes no `before` only when it saw this library without an
/// ordering problem, so any problem after the change counts as new and is
/// rejected. Returns whether the library after the change has no problem.
pub(crate) async fn validate_transition_from(
    tx: &Transaction<'_>,
    user: AuthenticatedUser,
    before: Option<OptionInputs>,
) -> Result<bool, ApiError> {
    let after = option_inputs::load_validated_contained_in_transaction(tx, user).await?;
    if after.graph_problem().is_some() {
        match before {
            Some(before) => reject_new_cycles(&option_inputs::validated_contained(before)?, &after)?,
            None => reject_cycles_new_since(None, &after)?,
        }
    }
    crate::issue_service::refresh_blocked_from(tx, user.id(), &after).await?;
    Ok(after.graph_problem().is_none())
}
