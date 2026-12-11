//! Why an empty Roll pool has no in-play faces.
//!
//! Derived from already-loaded inputs, so classification adds no database
//! work and never materializes a list or whole-library report.

use crate::option_inputs::OptionInputs;
use crate::reading_constraints::{constraint_edges, EligibleFrontier, Snapshot};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Why the Roll pool has no in-play faces.
///
/// Derived from the already-loaded Reading List inputs and the eligible frontier
/// set. This is a single reason, never a list or a whole-library report, and it
/// adds no database work: it exists so a genuinely non-empty library does not
/// render the false "reading queue is empty" state (#4441).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PoolReason {
    /// At least one next-unread frontier is eligible for the dice pool.
    Ready,
    /// The reader owns no series at all.
    NoSeries,
    /// In-play series exist, but every next-unread frontier waits on a prerequisite.
    AllBlocked,
    /// Every owned issue is read.
    AllCompleted,
    /// Unread issues exist, but none is in the active queue or all are excluded.
    AllOutOfPool,
    /// In-play frontiers exist, but the reader's Roll tag filters removed every
    /// eligible frontier.
    AllFilteredOut,
}

/// Classify an empty Roll pool without materializing any diagnostic rows.
pub fn pool_reason(inputs: &OptionInputs, candidates: &[EligibleFrontier]) -> PoolReason {
    if !candidates.is_empty() {
        return PoolReason::Ready;
    }
    if inputs.core.threads.is_empty() {
        return PoolReason::NoSeries;
    }
    let snapshot = Snapshot::from_inputs(inputs, &BTreeMap::new());
    let Ok(edges) = constraint_edges(&snapshot) else {
        return PoolReason::AllBlocked;
    };
    let excluded = &inputs.excluded_issue_ids;
    let incomplete: HashSet<i32> = inputs
        .core
        .issues
        .iter()
        .filter(|issue| issue.status != "read" && !excluded.contains(&issue.id))
        .map(|issue| issue.id)
        .collect();
    let blocked: HashSet<i32> = edges
        .iter()
        .filter(|edge| incomplete.contains(&edge.source_issue_id))
        .map(|edge| edge.target_issue_id)
        .collect();
    let mut next_unread: HashMap<i32, (i32, i32)> = HashMap::new();
    for issue in &inputs.core.issues {
        if issue.status != "unread" || excluded.contains(&issue.id) {
            continue;
        }
        let key = (issue.position, issue.id);
        let first = next_unread.entry(issue.thread_id).or_insert(key);
        if key < *first {
            *first = key;
        }
    }
    let active: HashSet<i32> = inputs
        .core
        .threads
        .iter()
        .filter(|thread| thread.status == "active")
        .map(|thread| thread.id)
        .collect();
    let mut blocked_frontier = false;
    for stored in &inputs.core.stored {
        if !active.contains(&stored.thread_id) || stored.queue_position < 1 {
            continue;
        }
        let Some((_, issue_id)) = next_unread.get(&stored.thread_id) else {
            continue;
        };
        if blocked.contains(issue_id) {
            blocked_frontier = true;
        } else {
            // Constraint-eligible frontier exists but the reported candidate set
            // is empty. With an active Roll tag filter this means every
            // constraint-eligible frontier was filtered out.
            if let Some(filter) = inputs.roll_tag_filter.as_ref() {
                if crate::roll_tag_filter_query::is_active(filter) {
                    return PoolReason::AllFilteredOut;
                }
            }
            // Defensive: no active filter, but candidates were empty.
            return PoolReason::Ready;
        }
    }
    if blocked_frontier {
        return PoolReason::AllBlocked;
    }
    if inputs
        .core
        .issues
        .iter()
        .any(|issue| issue.status == "unread")
    {
        return PoolReason::AllOutOfPool;
    }
    PoolReason::AllCompleted
}
