//! Strict-order reader explanations: name the earliest actual unmet entry.
use std::collections::HashMap;

pub(super) type ListPositions = HashMap<(i32, i32), usize>;

/// Eligibility decides which issues really block. Reader projection chooses
/// the earliest of those issues in the owning list, not the smallest issue ID.
pub(super) fn next_required_issue(
    list_id: i32,
    waiting: &[i32],
    positions: &ListPositions,
) -> Option<i32> {
    let mut earliest = None;
    for &issue_id in waiting {
        let rank = *positions.get(&(list_id, issue_id))?;
        let candidate = (rank, issue_id);
        if earliest.is_none_or(|prior| candidate < prior) {
            earliest = Some(candidate);
        }
    }
    earliest.map(|(_, issue_id)| issue_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_order_not_numeric_id_selects_the_first_actual_wait() {
        let positions = ListPositions::from([((7, 300), 0), ((7, 100), 1), ((7, 200), 2)]);
        assert_eq!(
            next_required_issue(7, &[100, 200, 300], &positions),
            Some(300)
        );
        // Eligibility already omitted 300 (read, excluded, skipped or exempt).
        assert_eq!(next_required_issue(7, &[100, 200], &positions), Some(100));
        assert_eq!(next_required_issue(7, &[], &positions), None);
    }

    #[test]
    fn positions_are_scoped_to_the_blocking_list() {
        let positions =
            ListPositions::from([((7, 300), 0), ((7, 100), 1), ((8, 100), 0), ((8, 300), 1)]);
        assert_eq!(next_required_issue(7, &[100, 300], &positions), Some(300));
        assert_eq!(next_required_issue(8, &[100, 300], &positions), Some(100));
        // Incomplete rank evidence must not invent which issue is first.
        assert_eq!(next_required_issue(8, &[100, 999], &positions), None);
    }

    #[test]
    fn every_strict_frontier_names_only_the_first_of_its_growing_prefix() {
        let positions: ListPositions = (1..=1_000)
            .rev()
            .enumerate()
            .map(|(rank, id)| ((7, id), rank))
            .collect();
        let mut waiting = Vec::new();
        for id in (1..=1_000).rev() {
            assert_eq!(
                next_required_issue(7, &waiting, &positions),
                (!waiting.is_empty()).then_some(1_000)
            );
            waiting.push(id);
            waiting.sort_unstable();
        }
    }
}
