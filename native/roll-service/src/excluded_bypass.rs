//! Bypass contraction for collection-excluded issues (#6744).
//!
//! A durable collection exclusion (volume, thread, or issue scoped) removes
//! its issues from future reading without touching history. When such an
//! excluded issue sits between two remaining issues — `A -> X -> B` — dropping
//! the incident edges would silently lose the `A`-before-`B` ordering, and
//! keeping an excluded prerequisite source would strand the whole snapshot.
//! Instead the canonical graph contracts excluded nodes: every path that
//! enters an excluded node from a remaining issue and leaves it to a
//! remaining issue becomes one direct bypass edge carrying the combined
//! provenance of the path. Stored dependency rows are never mutated here;
//! they stay in the database as audit data and this projection is derived
//! fresh on every load, so removing the exclusion restores the original
//! edges exactly.

use crate::reading_constraints::{ConstraintEdge, Issue};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Contract abandoned nodes out of `edges`.
///
/// Only *unread* collection-excluded issues are abandoned: a read issue that
/// happens to sit inside an excluded volume keeps its edges verbatim, so
/// read-state cycle detection is unchanged. Only remaining, non-excluded
/// sources originate bypass edges; an entry whose source is any excluded
/// issue (read or unread) is skipped, so a read-excluded source cannot
/// synthesize an edge into the remaining graph. Direct edges between two
/// remaining issues are kept verbatim. Paths whose interior nodes are all
/// abandoned become bypass edges, unless a direct edge already expresses the
/// same pair (the original constraint wins, so list runtime blockers are
/// never duplicated) or the path loops back to its own source. Paths with no
/// remaining entry simply drop: an abandoned prerequisite with nothing
/// upstream no longer blocks its target.
pub(crate) fn bypass_excluded_edges(
    edges: BTreeSet<ConstraintEdge>,
    issues: &[Issue],
    excluded: &BTreeSet<i32>,
) -> BTreeSet<ConstraintEdge> {
    let all_excluded = excluded;
    let excluded: BTreeSet<i32> = issues
        .iter()
        .filter(|issue| issue.status != "read" && all_excluded.contains(&issue.issue_id))
        .map(|issue| issue.issue_id)
        .collect();
    if excluded.is_empty() {
        return edges;
    }
    let direct: HashSet<(i32, i32)> = edges
        .iter()
        .map(|edge| (edge.source_issue_id, edge.target_issue_id))
        .collect();
    let mut adjacency: BTreeMap<i32, Vec<ConstraintEdge>> = BTreeMap::new();
    for edge in &edges {
        adjacency
            .entry(edge.source_issue_id)
            .or_default()
            .push(edge.clone());
    }
    let mut contracted: BTreeSet<ConstraintEdge> = edges
        .iter()
        .filter(|edge| {
            !excluded.contains(&edge.source_issue_id) && !excluded.contains(&edge.target_issue_id)
        })
        .cloned()
        .collect();

    for entry in &edges {
        // Only remaining, non-excluded sources originate bypass edges. An
        // entry whose source is any excluded issue (read or unread) is
        // skipped: a read-excluded source must not synthesize edges into
        // the remaining graph, where they would enter strict cycle
        // validation. Its incident edges stay verbatim in `contracted`.
        if all_excluded.contains(&entry.source_issue_id) || !excluded.contains(&entry.target_issue_id) {
            continue;
        }
        let mut visited: HashSet<i32> = HashSet::from([entry.target_issue_id]);
        let mut stack: Vec<(i32, Vec<String>, Vec<i32>)> = vec![(
            entry.target_issue_id,
            entry.provenance.clone(),
            vec![entry.target_issue_id],
        )];
        while let Some((node, provenance, via)) = stack.pop() {
            let Some(outgoing) = adjacency.get(&node) else {
                continue;
            };
            for next in outgoing {
                if !excluded.contains(&next.target_issue_id) {
                    if next.target_issue_id == entry.source_issue_id
                        || direct.contains(&(entry.source_issue_id, next.target_issue_id))
                    {
                        continue;
                    }
                    let mut combined = provenance.clone();
                    combined.extend(next.provenance.iter().cloned());
                    combined.push(format!("bypassed_excluded_issues:{via:?}"));
                    contracted.insert(ConstraintEdge {
                        source_issue_id: entry.source_issue_id,
                        target_issue_id: next.target_issue_id,
                        origin: format!(
                            "bypass via excluded issues {via:?}: {} -> {}",
                            entry.origin, next.origin
                        ),
                        prerequisite_origin: next
                            .prerequisite_origin
                            .clone()
                            .or_else(|| entry.prerequisite_origin.clone()),
                        provenance: combined,
                        list_id: entry.list_id.or(next.list_id),
                    });
                } else if visited.insert(next.target_issue_id) {
                    let mut combined = provenance.clone();
                    combined.extend(next.provenance.iter().cloned());
                    let mut next_via = via.clone();
                    next_via.push(next.target_issue_id);
                    stack.push((next.target_issue_id, combined, next_via));
                }
            }
        }
    }
    contracted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(source: i32, target: i32, origin: &str) -> ConstraintEdge {
        ConstraintEdge {
            source_issue_id: source,
            target_issue_id: target,
            origin: origin.into(),
            prerequisite_origin: None,
            provenance: vec![],
            list_id: None,
        }
    }

    fn issue(id: i32, status: &str) -> Issue {
        Issue {
            issue_id: id,
            thread_id: 1,
            position: id,
            status: status.into(),
        }
    }

    fn unread(ids: &[i32]) -> Vec<Issue> {
        ids.iter().map(|id| issue(*id, "unread")).collect()
    }

    fn pairs(edges: &BTreeSet<ConstraintEdge>) -> Vec<(i32, i32)> {
        edges
            .iter()
            .map(|edge| (edge.source_issue_id, edge.target_issue_id))
            .collect()
    }

    #[test]
    fn bypass_retains_incoming_to_outgoing_ordering_through_excluded_chain() {
        let mut edges = BTreeSet::new();
        edges.insert(ConstraintEdge {
            prerequisite_origin: Some("reader".into()),
            provenance: vec!["incoming evidence".into()],
            ..edge(1, 10, "prerequisite 41 (reader)")
        });
        edges.insert(edge(10, 11, "Thread Dropped series order"));
        edges.insert(ConstraintEdge {
            prerequisite_origin: Some("unknown".into()),
            provenance: vec!["historical classification unknown".into()],
            ..edge(11, 2, "prerequisite 42 (unknown)")
        });
        let contracted =
            bypass_excluded_edges(edges, &unread(&[1, 2, 10, 11]), &BTreeSet::from([10, 11]));
        assert_eq!(pairs(&contracted), vec![(1, 2)]);
        let bypass = contracted.iter().next().expect("one bypass edge");
        assert!(bypass
            .origin
            .starts_with("bypass via excluded issues [10, 11]"));
        assert!(bypass.provenance.contains(&"incoming evidence".to_string()));
        assert!(bypass
            .provenance
            .contains(&"historical classification unknown".to_string()));
        assert_eq!(bypass.prerequisite_origin.as_deref(), Some("unknown"));
    }

    #[test]
    fn abandoned_prerequisite_without_incoming_edge_no_longer_blocks() {
        let mut edges = BTreeSet::new();
        edges.insert(edge(10, 2, "prerequisite 7 (reader)"));
        let contracted = bypass_excluded_edges(edges, &unread(&[1, 2, 10]), &BTreeSet::from([10]));
        assert!(contracted.is_empty());
    }

    #[test]
    fn existing_direct_edge_wins_over_bypass_duplicate() {
        let mut edges = BTreeSet::new();
        edges.insert(edge(1, 2, "list X strict order"));
        edges.insert(edge(1, 10, "list X strict order"));
        edges.insert(edge(10, 2, "list X strict order"));
        let contracted = bypass_excluded_edges(edges, &unread(&[1, 2, 10]), &BTreeSet::from([10]));
        assert_eq!(pairs(&contracted), vec![(1, 2)]);
        assert_eq!(
            contracted.iter().next().expect("direct").origin,
            "list X strict order"
        );
    }

    #[test]
    fn bypass_through_excluded_node_preserves_cycle_detection() {
        // A -> X(excluded) -> B plus B -> A must remain a cycle (A -> B, B -> A)
        // after contraction, so authoring validation still rejects it.
        let mut edges = BTreeSet::new();
        edges.insert(edge(1, 10, "prerequisite 1 (reader)"));
        edges.insert(edge(10, 2, "prerequisite 2 (reader)"));
        edges.insert(edge(2, 1, "prerequisite 3 (reader)"));
        let contracted = bypass_excluded_edges(edges, &unread(&[1, 2, 10]), &BTreeSet::from([10]));
        assert_eq!(pairs(&contracted), vec![(1, 2), (2, 1)]);
    }
    #[test]
    fn read_excluded_source_originates_no_bypass_edges() {
        // Issue 12 is read and lives inside the excluded volume. An edge from
        // it into the abandoned chain must not synthesize a bypass into the
        // remaining graph: a remaining issue with an edge back into the read
        // issue would otherwise produce a false cycle in strict validation.
        let issues = vec![
            issue(2, "unread"),
            issue(12, "read"),
            issue(13, "unread"),
        ];
        let mut edges = BTreeSet::new();
        edges.insert(edge(12, 13, "series order"));
        edges.insert(edge(13, 2, "series order"));
        edges.insert(edge(2, 12, "prerequisite 2 (reader)"));
        let contracted = bypass_excluded_edges(edges, &issues, &BTreeSet::from([12, 13]));
        assert_eq!(pairs(&contracted), vec![(2, 12)]);
    }

    #[test]
    fn read_excluded_issue_keeps_its_edges_verbatim() {
        // A read issue inside an excluded volume is history, not abandoned:
        // contracting it would erase a genuine cycle through it.
        let issues = vec![issue(1, "unread"), issue(10, "read"), issue(2, "unread")];
        let mut edges = BTreeSet::new();
        edges.insert(edge(1, 10, "prerequisite 1 (reader)"));
        edges.insert(edge(10, 2, "Thread X series order"));
        edges.insert(edge(2, 1, "prerequisite 2 (reader)"));
        let contracted = bypass_excluded_edges(edges, &issues, &BTreeSet::from([10]));
        assert_eq!(pairs(&contracted), vec![(1, 10), (2, 1), (10, 2)]);
    }
}
