//! Wiring of the persistent Roll tag constraint into the canonical pool reads.
//!
//! [`crate::reading_constraints`] remains the only eligibility authority.
//! These helpers apply the reader-owned tag filter to frontiers it already
//! evaluated, then keep the existing die, browser-snooze and empty-pool rules
//! in one place for bootstrap, offer and the scoped eligible-identifier read.

use crate::{
    db,
    option_inputs::OptionInputs,
    reading_constraints::{pool_reason, EligibleFrontier, PoolReason, ValidatedReadingInputs},
    roll_pool::offer_frontiers,
    roll_resources::RollEligibleIssueIdsResponse,
    roll_tag_filter_query::{filter_frontiers, FilteredFrontiers},
    ApiError, AppState,
};
use std::collections::HashSet;

/// Classify an empty Roll pool after the reader's optional tag constraint.
///
/// `candidates` is the unfiltered Reading List frontier set; `filtered` is the
/// same set after the persistent Roll tag constraint. A non-empty frontier set
/// reduced to nothing by an active constraint is [`PoolReason::AllFiltered`],
/// never a false "completed" or "blocked" explanation. The other reasons keep
/// coming from [`pool_reason`] so Queue and Roll do not disagree.
pub(crate) fn filtered_pool_reason(
    inputs: &OptionInputs,
    candidates: &[EligibleFrontier],
    filtered: &[EligibleFrontier],
    filters_active: bool,
) -> PoolReason {
    if filters_active && !candidates.is_empty() && filtered.is_empty() {
        return PoolReason::AllFiltered;
    }
    pool_reason(inputs, candidates)
}

/// Apply the constraint, the die bound and browser snoozes for bootstrap, and
/// derive the truthful empty-pool reason from the same validated inputs.
pub(crate) async fn bootstrap_pool(
    conn: &deadpool_postgres::Object,
    user: crate::auth::AuthenticatedUser,
    validated: &ValidatedReadingInputs,
    candidates: &[EligibleFrontier],
    headers: &axum::http::HeaderMap,
) -> Result<(Vec<EligibleFrontier>, HashSet<i32>, PoolReason), ApiError> {
    let filtered = filter_frontiers(conn, user.id(), candidates).await?;
    let pool_reason = filtered_pool_reason(
        validated.inputs(),
        candidates,
        &filtered.frontiers,
        filtered.filters_active,
    );
    let excluded = crate::roll_pool::browser_snoozes(headers);
    let die = crate::dice_state::owner_die(conn, user).await?;
    let eligible = offer_frontiers(&filtered.frontiers, &excluded, die);
    Ok((eligible, excluded, pool_reason))
}

/// Load the tag constraint for the offer write before its pending transaction.
pub(crate) async fn offer_filtered(
    state: &AppState,
    user_id: i32,
    candidates: &[EligibleFrontier],
) -> Result<FilteredFrontiers, ApiError> {
    let conn = db::checkout(state).await?;
    filter_frontiers(&conn, user_id, candidates).await
}

/// The offer's user-facing error for an empty automatic pool.
pub(crate) fn empty_pool(has_candidates: bool, only_filters: bool) -> ApiError {
    ApiError::BadRequest(if only_filters {
        "No eligible comics match your Roll tag filters. Clear or change the filters in Roll."
            .to_string()
    } else if has_candidates {
        "No other eligible comics remain. Reset Dice to clear temporary snoozes, or wait until tomorrow.".to_string()
    } else {
        "No eligible comics to roll. Add comics or resolve reading constraints.".to_string()
    })
}

/// Select the committed die's eligible identifiers.
///
/// Browser snoozes are excluded before the committed die limit, exactly as
/// [`crate::roll_pool::offer_frontiers`] does for `POST /api/v2/roll/offer`.
/// An unacted-on offer remains in the pool when eligible and in range: the
/// die step and exclusion a later Roll Again records are not previewed here.
pub(crate) fn select_eligible(
    die_after: Option<i32>,
    snoozed: &HashSet<i32>,
    filtered: FilteredFrontiers,
    candidates: &[EligibleFrontier],
    validated: &ValidatedReadingInputs,
) -> Result<RollEligibleIssueIdsResponse, ApiError> {
    let die = crate::dice_state::projected_die(die_after);
    let pool = offer_frontiers(&filtered.frontiers, snoozed, die);
    // Derived before the die bound and browser snoozes so an empty pool that is
    // only snoozed still reports `ready` and the frontend owns that copy.
    let pool_reason = filtered_pool_reason(
        validated.inputs(),
        candidates,
        &filtered.frontiers,
        filtered.filters_active,
    );
    Ok(RollEligibleIssueIdsResponse {
        die,
        issue_ids: pool.iter().map(|item| item.issue_id).collect(),
        thread_ids: pool.iter().map(|item| item.thread_id).collect(),
        pool_reason,
    })
}

#[cfg(test)]
mod tests {
    use super::empty_pool;

    #[test]
    fn exhaustion_is_distinct_from_having_no_eligible_comics_or_filtered_matches() {
        assert!(empty_pool(true, false)
            .detail()
            .starts_with("No other eligible comics remain."));
        assert!(empty_pool(false, false)
            .detail()
            .starts_with("No eligible comics to roll."));
        assert!(empty_pool(true, true)
            .detail()
            .starts_with("No eligible comics match your Roll tag filters."));
    }
}
