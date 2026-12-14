//! Reading List eligibility evaluation for native Rust.
//! Mirrors Python's reading_list_evaluator.evaluate() function.

use crate::reading_constraints::{
    Blocker, ConstraintEdge, ThreadEligibility, ValidatedReadingInputs, ValidationError,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Evaluate the complete reading constraint graph and produce thread eligibility.
/// Mirrors Python's reading_list_evaluator.evaluate().
pub fn evaluate(
    validated: &ValidatedReadingInputs,
) -> Result<HashMap<i32, ThreadEligibility>, crate::ApiError> {
    let inputs = validated.inputs();
    let _topological_order = validated.topological_order();

    // Build issue -> thread mapping
    let issue_thread: HashMap<i32, i32> = inputs
        .core
        .issues
        .iter()
        .map(|i| (i.id, i.thread_id))
        .collect();

    // Build thread -> issues in position order
    let mut thread_issues: BTreeMap<i32, Vec<(i32, i32)>> = BTreeMap::new();
    for issue in &inputs.core.issues {
        thread_issues
            .entry(issue.thread_id)
            .or_default()
            .push((issue.position, issue.id));
    }
    for issues in thread_issues.values_mut() {
        issues.sort_unstable();
    }

    // Build adjacency for topological processing
    let mut incoming: HashMap<i32, Vec<ConstraintEdge>> = HashMap::new();
    let edges = validated.unsatisfied_edges().map_err(|e| match e {
        ValidationError::InvalidSnapshot { message } => crate::ApiError::Internal(message),
        ValidationError::Cycle {
            message: _,
            edges: _,
        } => crate::ApiError::Internal("Reading constraint cycle".to_string()),
    })?;

    for edge in edges {
        incoming.entry(edge.target_issue_id).or_default().push(edge);
    }

    // Determine read status and excluded status
    let read_issues: HashSet<i32> = inputs
        .core
        .issues
        .iter()
        .filter(|i| i.status == "read" || inputs.excluded_issue_ids.contains(&i.id))
        .map(|i| i.id)
        .collect();

    let issue_on_sale: HashMap<i32, Option<String>> = inputs
        .core
        .issues
        .iter()
        .map(|i| (i.id, i.on_sale_date.clone()))
        .collect();
    let as_of_date = validated.inputs().as_of_date;

    // Process in topological order to find first unread issue per thread
    let mut next_unread: HashMap<i32, i32> = HashMap::new();
    let mut issue_satisfied: HashMap<i32, bool> = HashMap::new();

    for &issue_id in _topological_order {
        let is_read = read_issues.contains(&issue_id);
        let is_satisfied = is_read;

        issue_satisfied.insert(issue_id, is_satisfied);

        if !is_satisfied && !next_unread.contains_key(&issue_thread[&issue_id]) {
            next_unread.insert(issue_thread[&issue_id], issue_id);
        }
    }

    // Build thread eligibility
    let mut result = HashMap::new();

    for thread in &inputs.core.threads {
        if thread.status != "active" {
            result.insert(
                thread.id,
                ThreadEligibility {
                    thread_id: thread.id,
                    next_issue_id: None,
                    eligible: false,
                    blockers: vec![],
                },
            );
            continue;
        }

        let next_issue_id = next_unread.get(&thread.id).copied();

        let Some(next_issue_id) = next_issue_id else {
            result.insert(
                thread.id,
                ThreadEligibility {
                    thread_id: thread.id,
                    next_issue_id: None,
                    eligible: false,
                    blockers: vec![],
                },
            );
            continue;
        };

        // Check if this issue is blocked by unsatisfied edges
        let empty_vec: Vec<ConstraintEdge> = vec![];
        let blocked_edges: Vec<&ConstraintEdge> = incoming
            .get(&next_issue_id)
            .unwrap_or(&empty_vec)
            .iter()
            .filter(|e| !read_issues.contains(&e.source_issue_id))
            .collect();

        let release_blocker = issue_on_sale
            .get(&next_issue_id)
            .and_then(|d| d.as_deref())
            .filter(|d| crate::reading_constraints::is_future_release(Some(*d), as_of_date))
            .map(crate::reading_constraints::release_date_blocker);

        if blocked_edges.is_empty() && release_blocker.is_none() {
            result.insert(
                thread.id,
                ThreadEligibility {
                    thread_id: thread.id,
                    next_issue_id: Some(next_issue_id),
                    eligible: true,
                    blockers: vec![],
                },
            );
            continue;
        }
        if blocked_edges.is_empty() {
            result.insert(
                thread.id,
                ThreadEligibility {
                    thread_id: thread.id,
                    next_issue_id: Some(next_issue_id),
                    eligible: false,
                    blockers: release_blocker.into_iter().collect(),
                },
            );
            continue;
        }

        // Group blockers by kind and list_id
        let mut blocker_map: BTreeMap<(String, Option<i32>), Blocker> = BTreeMap::new();

        for edge in blocked_edges {
            let key = (edge.origin.clone(), edge.list_id);

            let entry = blocker_map.entry(key).or_insert_with(|| {
                if edge.prerequisite_origin.is_some() {
                    Blocker {
                        kind: "prerequisite".to_string(),
                        list_id: None,
                        waiting_on_issue_ids: vec![],
                        prerequisite_id: edge
                            .origin
                            .strip_prefix("prerequisite ")
                            .and_then(|s| s.split_whitespace().next())
                            .and_then(|s| s.parse().ok()),
                        gate_issue_id: None,
                        origin: edge.prerequisite_origin.clone(),
                        provenance: edge.provenance.clone(),
                        release_date: None,
                    }
                } else if edge.origin.contains("hold") {
                    Blocker {
                        kind: "hold".to_string(),
                        list_id: edge.list_id,
                        waiting_on_issue_ids: vec![],
                        prerequisite_id: None,
                        gate_issue_id: None,
                        origin: None,
                        provenance: vec![],
                        release_date: None,
                    }
                } else if edge.origin.contains("strict_order")
                    || edge.origin.contains("strict order")
                {
                    Blocker {
                        kind: "strict_order".to_string(),
                        list_id: edge.list_id,
                        waiting_on_issue_ids: vec![],
                        prerequisite_id: None,
                        gate_issue_id: None,
                        origin: None,
                        provenance: vec![],
                        release_date: None,
                    }
                } else if edge.origin.contains("after_previous") {
                    Blocker {
                        kind: "after_previous".to_string(),
                        list_id: edge.list_id,
                        waiting_on_issue_ids: vec![],
                        prerequisite_id: None,
                        gate_issue_id: None,
                        origin: None,
                        provenance: vec![],
                        release_date: None,
                    }
                } else {
                    Blocker {
                        kind: edge.origin.clone(),
                        list_id: None,
                        waiting_on_issue_ids: vec![],
                        prerequisite_id: None,
                        gate_issue_id: None,
                        origin: None,
                        provenance: vec![],
                        release_date: None,
                    }
                }
            });

            entry.waiting_on_issue_ids.push(edge.source_issue_id);
        }

        let mut blockers: Vec<Blocker> = blocker_map.into_values().collect();

        // Sort waiting_on_issue_ids for deterministic output
        for blocker in &mut blockers {
            blocker.waiting_on_issue_ids.sort_unstable();
            blocker.waiting_on_issue_ids.dedup();
        }
        // Match Python's stable reader-facing blocker order so projected
        // reasons and deduplicated requirement labels stay identical.
        blockers.sort_by(|left, right| {
            (
                &left.kind,
                left.list_id.unwrap_or(-1),
                left.gate_issue_id.unwrap_or(-1),
                left.prerequisite_id.unwrap_or(-1),
                &left.waiting_on_issue_ids,
            )
                .cmp(&(
                    &right.kind,
                    right.list_id.unwrap_or(-1),
                    right.gate_issue_id.unwrap_or(-1),
                    right.prerequisite_id.unwrap_or(-1),
                    &right.waiting_on_issue_ids,
                ))
        });
        if let Some(release_blocker) = release_blocker {
            blockers.push(release_blocker);
        }

        result.insert(
            thread.id,
            ThreadEligibility {
                thread_id: thread.id,
                next_issue_id: Some(next_issue_id),
                eligible: false,
                blockers,
            },
        );
    }

    // A persisted cycle is isolated to its own Threads. Healthy Threads above
    // keep their normal frontiers; affected Threads are blocked with the exact
    // cyclic Issues so Queue/Roll can name a repair instead of returning 500.
    if validated.graph_problem().is_some() {
        for thread in &inputs.core.threads {
            if thread.status != "active" || !validated.affected_thread_ids().contains(&thread.id) {
                continue;
            }
            let mut cyclic_here: Vec<i32> = validated
                .cyclic_issue_ids()
                .iter()
                .filter(|issue_id| issue_thread.get(issue_id) == Some(&thread.id))
                .copied()
                .collect();
            cyclic_here.sort_unstable();
            let next_issue_id = inputs
                .core
                .issues
                .iter()
                .filter(|issue| {
                    issue.thread_id == thread.id && validated.cyclic_issue_ids().contains(&issue.id)
                })
                .min_by_key(|issue| (issue.position, issue.id))
                .map(|issue| issue.id);
            result.insert(
                thread.id,
                ThreadEligibility {
                    thread_id: thread.id,
                    next_issue_id,
                    eligible: false,
                    blockers: vec![Blocker {
                        kind: "reading_cycle".to_string(),
                        list_id: None,
                        waiting_on_issue_ids: cyclic_here,
                        prerequisite_id: None,
                        gate_issue_id: None,
                        origin: None,
                        provenance: vec![],
                        release_date: None,
                    }],
                },
            );
        }
    }

    Ok(result)
}

#[cfg(test)]
mod frontier_gate_tests;
#[cfg(test)]
mod tests;
