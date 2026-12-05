//! Shared bounding for the Reading List Roll pool.
//!
//! Bootstrap, scoped resources and Roll offers rank the same validated frontiers.
//! Exclude browser snoozes before taking the first die-sized window (#6029).
//! Only genuine eligible non-snoozed scarcity leaves faces empty.
//! Legacy session skips and durable backoff remain outside this pool.
use crate::reading_constraints::{EligibleFrontier, OptionInputs, PoolReason};
use std::collections::HashSet;

/// Maximum number of browser-supplied temporary snoozes one Roll request
/// accepts, whether they arrive in a request body or in a query parameter.
pub(crate) const MAX_TEMPORARY_SNOOZES: usize = 200;

/// Exclude snoozed candidates before bounding the ranked pool.
pub(crate) fn bounded_pool<T>(
    candidates: impl IntoIterator<Item = T>,
    is_excluded: impl Fn(&T) -> bool,
    die: i32,
) -> Vec<T> {
    candidates
        .into_iter()
        .filter(|candidate| !is_excluded(candidate))
        .take(die.max(0) as usize)
        .collect()
}

/// Unexcluded reference pool used to verify legacy state has no authority.
#[cfg(test)]
pub(crate) fn in_play_frontiers(
    candidates: &[EligibleFrontier],
    die: i32,
) -> Vec<EligibleFrontier> {
    bounded_pool(candidates.iter().copied(), |_| false, die)
}

/// The offer pool: the first `die` eligible frontiers not temporarily snoozed.
pub(crate) fn offer_frontiers(
    candidates: &[EligibleFrontier],
    excluded: &HashSet<i32>,
    die: i32,
) -> Vec<EligibleFrontier> {
    bounded_pool(
        candidates.iter().copied(),
        |candidate| excluded.contains(&candidate.thread_id),
        die,
    )
}

/// Read only the existing browser snooze cookie. Malformed or oversized hints
/// cannot change the authoritative owner-scoped eligibility constraints.
pub(crate) fn browser_snoozes(headers: &axum::http::HeaderMap) -> HashSet<i32> {
    headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .find_map(|entry| entry.trim().strip_prefix("comicpile_roll_snoozes="))
        .and_then(|raw| {
            if raw.len() > 4096 {
                return None;
            }
            // encodeURIComponent encodes JSON brackets and commas. No other
            // escapes occur in the positive integer array written by the client.
            let decoded = raw
                .replace("%5B", "[")
                .replace("%5b", "[")
                .replace("%5D", "]")
                .replace("%5d", "]")
                .replace("%2C", ",")
                .replace("%2c", ",");
            let ids: Vec<i32> = serde_json::from_str(&decoded).ok()?;
            (ids.len() <= MAX_TEMPORARY_SNOOZES && ids.iter().all(|id| *id > 0))
                .then(|| ids.into_iter().collect())
        })
        .unwrap_or_default()
}

/// Classify an empty Roll pool after the reader's optional tag constraint.
///
/// A non-empty frontier set reduced to nothing by an active tag constraint is
/// [`PoolReason::AllFiltered`]; every other reason still comes from
/// [`pool_reason`] so Queue and Roll stay aligned.
pub(crate) fn filtered_pool_reason(
    inputs: &OptionInputs,
    candidates: &[EligibleFrontier],
    filtered: &[EligibleFrontier],
    filters_active: bool,
) -> PoolReason {
    if filters_active && !candidates.is_empty() && filtered.is_empty() {
        return PoolReason::AllFiltered;
    }
    crate::reading_constraints::pool_reason(inputs, candidates)
}

/// The empty-pool error for a Roll evaluation, including the reader-owned tag
/// filter exhaustion copy.
pub(crate) fn empty_pool(has_candidates: bool, only_filters: bool) -> crate::ApiError {
    crate::ApiError::BadRequest(if only_filters {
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
    filtered: crate::roll_tag_filter_query::FilteredFrontiers,
    candidates: &[crate::reading_constraints::EligibleFrontier],
    validated: &crate::reading_constraints::ValidatedReadingInputs,
) -> Result<RollEligibleIssueIdsResponse, crate::ApiError> {
    let die = crate::dice_state::projected_die(die_after);
    let pool = offer_frontiers(&filtered.frontiers, snoozed, die);
    // A single reason, derived from the same validated inputs, keeps the
    // empty pool state truthful without re-materializing whole-library
    // diagnostics and without adding database work. It intentionally uses
    // `candidates` before the die bound and browser snoozes, so a pool that
    // is empty only because every face was snoozed still reports `ready`
    // and the frontend's snoozed copy owns the explanation.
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
    use super::*;

    fn frontier(thread_id: i32) -> EligibleFrontier {
        EligibleFrontier {
            thread_id,
            issue_id: thread_id * 100,
            queue_position: thread_id,
        }
    }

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

    #[test]
    fn snoozed_faces_replenish_in_queue_order() {
        let candidates: Vec<_> = (1..=12).map(frontier).collect();
        let excluded = HashSet::from([2, 3]);

        // Snoozes are removed first, so ranks 11 and 12 fill the vacant faces.
        let offer = offer_frontiers(&candidates, &excluded, 10);
        let ids: Vec<_> = offer.iter().map(|candidate| candidate.thread_id).collect();
        assert_eq!(ids, vec![1, 4, 5, 6, 7, 8, 9, 10, 11, 12]);

        let in_play = in_play_frontiers(&candidates, 10);
        assert_eq!(
            in_play
                .iter()
                .map(|candidate| candidate.thread_id)
                .collect::<Vec<_>>(),
            (1..=10).collect::<Vec<_>>(),
            "the unexcluded reference ignores temporary and legacy exclusions"
        );
        assert_eq!(
            in_play,
            offer_frontiers(&candidates, &HashSet::new(), 10),
            "empty-exclusion offer and bootstrap must expose the same faces"
        );
    }

    #[test]
    fn every_die_replenishes_until_genuine_scarcity() {
        let candidates: Vec<_> = (1..=45).map(frontier).collect();
        let mut snoozed = HashSet::from([30, 44]);
        for passed in 1..=6 {
            snoozed.insert(passed);
            for die in [2, 4, 6, 8, 10, 12, 20] {
                let ids: Vec<_> = offer_frontiers(&candidates, &snoozed, die)
                    .iter()
                    .map(|candidate| candidate.thread_id)
                    .collect();
                assert_eq!(ids, (passed + 1..=passed + die).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn snoozing_the_initial_window_replenishes_then_exhausts_only_at_scarcity() {
        let candidates: Vec<_> = (1..=45).map(frontier).collect();
        for (excluded_count, expected_count) in [(20, 20), (26, 19), (44, 1), (45, 0)] {
            let excluded = (1..=excluded_count).collect();
            let pool = offer_frontiers(&candidates, &excluded, 20);
            assert_eq!(pool.len(), expected_count);
            let ids: Vec<_> = pool.iter().map(|candidate| candidate.thread_id).collect();
            assert_eq!(
                ids,
                (excluded_count + 1..=45)
                    .take(expected_count)
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(offer_frontiers(&candidates, &HashSet::new(), 20).len(), 20);
    }

    #[test]
    fn browser_cookie_is_bounded_and_malformed_hints_are_ignored() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            "other=value; comicpile_roll_snoozes=%5B2%2C7%5D"
                .parse()
                .unwrap(),
        );
        assert_eq!(browser_snoozes(&headers), HashSet::from([2, 7]));
        for raw in ["[0]", "[-1]", "null", "[2,", "[2147483648]"] {
            headers.insert(
                axum::http::header::COOKIE,
                format!("comicpile_roll_snoozes={raw}").parse().unwrap(),
            );
            assert!(browser_snoozes(&headers).is_empty());
        }
        headers.insert(
            axum::http::header::COOKIE,
            format!(
                "comicpile_roll_snoozes={}",
                serde_json::to_string(&vec![1; 201]).unwrap()
            )
            .parse()
            .unwrap(),
        );
        assert!(browser_snoozes(&headers).is_empty());
        headers.remove(axum::http::header::COOKIE);
        assert!(browser_snoozes(&headers).is_empty());
    }

    #[test]
    fn exhausted_library_stays_empty_until_snoozes_are_cleared() {
        let candidates: Vec<_> = (1..=45).map(frontier).collect();
        let excluded = (1..=45).collect();
        assert!(offer_frontiers(&candidates, &excluded, 20).is_empty());
        assert_eq!(offer_frontiers(&candidates, &HashSet::new(), 20).len(), 20);
    }

    #[test]
    fn selecting_more_faces_than_candidates_is_bounded_by_the_pool() {
        let candidates: Vec<_> = (1..=3).map(frontier).collect();
        assert_eq!(in_play_frontiers(&candidates, 10), candidates);
        assert!(in_play_frontiers(&candidates, 0).is_empty());
        assert!(in_play_frontiers(&[], 10).is_empty());
    }
}
