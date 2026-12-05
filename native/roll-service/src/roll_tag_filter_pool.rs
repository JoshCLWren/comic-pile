//! Apply reader-owned Roll tag constraints to the canonical candidate pool.
//!
//! The Reading List engine remains the only eligibility authority. This module
//! folds its already-evaluated frontiers through the persistent tag constraint
//! and explains an empty result, so Bootstrap, the scoped eligible-identifier
//! read and `POST /api/v2/roll/offer` all narrow the same pool exactly once.
use crate::{
    db,
    option_inputs::{self, OptionInputs},
    reading_constraints::{pool_reason, EligibleFrontier, PoolReason, ValidatedReadingInputs},
    roll_tag_filter_query::{filter_frontiers, FilteredFrontiers},
    ApiError, AppState,
};

/// Validated Reading List inputs, their unfiltered frontiers, and the same
/// frontiers after the reader's persistent Roll tag constraint.
pub(crate) struct ScopedFrontiers {
    pub validated: ValidatedReadingInputs,
    pub candidates: Vec<EligibleFrontier>,
    pub filtered: FilteredFrontiers,
}

/// The Roll offer error for an exhausted pool or an active tag constraint
/// that matched nothing.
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

/// Narrow already-evaluated candidates with one bounded effective-tag read.
pub(crate) async fn narrow(
    state: &AppState,
    user_id: i32,
    candidates: &[EligibleFrontier],
) -> Result<FilteredFrontiers, ApiError> {
    let conn = db::checkout(state).await?;
    let filtered = filter_frontiers(&conn, user_id, candidates).await?;
    drop(conn);
    Ok(filtered)
}

/// Validate one assembled snapshot, then narrow its frontiers for the reader.
pub(crate) async fn scope(
    state: &AppState,
    user_id: i32,
    inputs: OptionInputs,
) -> Result<ScopedFrontiers, ApiError> {
    let validated = option_inputs::validated_contained(inputs)?;
    let candidates = validated.eligible_frontiers().map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid reading constraints".to_string())
    })?;
    let filtered = narrow(state, user_id, &candidates).await?;
    Ok(ScopedFrontiers {
        validated,
        candidates,
        filtered,
    })
}

impl FilteredFrontiers {
    /// Classify the empty pool against the unfiltered candidates.
    pub(crate) fn pool_reason(
        &self,
        inputs: &OptionInputs,
        candidates: &[EligibleFrontier],
    ) -> PoolReason {
        filtered_pool_reason(inputs, candidates, &self.frontiers, self.filters_active)
    }
}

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
