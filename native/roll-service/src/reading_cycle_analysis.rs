//! Cycle analysis for reading-constraint graphs (#6746 extraction).
//!
//! Moved from `reading_constraints` to keep that canonical evaluator module
//! under the file-size ratchet; behavior is unchanged.

use crate::reading_constraints::{ConstraintEdge, Snapshot};
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet},
};

/// One concrete cycle, with the edges that close it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphCycle {
    pub message: String,
    pub edges: Vec<ConstraintEdge>,
}

/// A persisted cyclic subgraph, isolated from the rest of the reader's graph.
///
/// Read paths use this to keep healthy Threads usable while naming the exact
/// written constraints that must be repaired. It is never produced by a write
/// path: authoring still rejects the complete graph before commit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct GraphProblem {
    pub cycles: Vec<GraphCycle>,
    /// Every stored edge internal to a cyclic component, used to offer repairs.
    pub affected_edges: Vec<ConstraintEdge>,
    pub cyclic_issue_ids: BTreeSet<i32>,
    pub affected_thread_ids: BTreeSet<i32>,
    pub affected_list_ids: BTreeSet<i32>,
}
impl GraphProblem {
    /// Reader-facing summary suitable for a containment error response.
    pub fn summary(&self) -> String {
        self.cycles
            .first()
            .map(|cycle| cycle.message.clone())
            .unwrap_or_else(|| "Reading constraint cycle".to_string())
    }
}

/// Strongly connected components, including single-node self-loops.
pub(crate) fn cyclic_components(
    issue_ids: &BTreeSet<i32>,
    edges: &BTreeSet<ConstraintEdge>,
) -> Vec<Vec<i32>> {
    let mut adjacency: BTreeMap<i32, Vec<i32>> = issue_ids.iter().map(|id| (*id, vec![])).collect();
    let mut reverse: BTreeMap<i32, Vec<i32>> = issue_ids.iter().map(|id| (*id, vec![])).collect();
    let mut self_loops = HashSet::new();
    for edge in edges {
        if edge.source_issue_id == edge.target_issue_id {
            self_loops.insert(edge.source_issue_id);
            continue;
        }
        adjacency
            .entry(edge.source_issue_id)
            .or_default()
            .push(edge.target_issue_id);
        reverse
            .entry(edge.target_issue_id)
            .or_default()
            .push(edge.source_issue_id);
    }

    let mut visited = HashSet::new();
    let mut finish: Vec<i32> = Vec::with_capacity(issue_ids.len());
    for &start in issue_ids {
        if visited.contains(&start) {
            continue;
        }
        let mut stack = vec![(start, false)];
        while let Some((node, post)) = stack.pop() {
            if post {
                finish.push(node);
                continue;
            }
            if !visited.insert(node) {
                continue;
            }
            stack.push((node, true));
            for &next in adjacency.get(&node).into_iter().flatten().rev() {
                if !visited.contains(&next) {
                    stack.push((next, false));
                }
            }
        }
    }

    let mut assigned = HashSet::new();
    let mut components = vec![];
    for &start in finish.iter().rev() {
        if !assigned.insert(start) {
            continue;
        }
        let mut component = vec![];
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            component.push(node);
            for &next in reverse.get(&node).into_iter().flatten() {
                if assigned.insert(next) {
                    stack.push(next);
                }
            }
        }
        let cyclic = component.len() > 1 || self_loops.contains(&start);
        if cyclic {
            components.push(component);
        }
    }
    components
}

/// Find one concrete cycle through `start` inside its strongly connected component.
pub(crate) fn cycle_path(
    start: i32,
    component: &HashSet<i32>,
    by_source: &BTreeMap<i32, Vec<ConstraintEdge>>,
) -> Option<Vec<ConstraintEdge>> {
    let mut visited = HashSet::from([start]);
    let mut path: Vec<ConstraintEdge> = vec![];
    let mut stack: Vec<(i32, usize)> = vec![(start, 0)];
    while let Some((node, index)) = stack.last_mut() {
        let outgoing = by_source.get(node).map(Vec::as_slice).unwrap_or(&[]);
        let Some(edge) = outgoing.get(*index) else {
            stack.pop();
            if !path.is_empty() {
                path.pop();
            }
            continue;
        };
        *index += 1;
        if !component.contains(&edge.target_issue_id) {
            continue;
        }
        if edge.target_issue_id == start {
            let mut cycle = path.clone();
            cycle.push(edge.clone());
            return Some(cycle);
        }
        if visited.insert(edge.target_issue_id) {
            path.push(edge.clone());
            stack.push((edge.target_issue_id, 0));
        }
    }
    None
}

pub(crate) fn cycle_message(edges: &[ConstraintEdge]) -> String {
    let description = edges
        .iter()
        .map(|edge| {
            format!(
                "Issue {} --[{}]--> Issue {}",
                edge.source_issue_id, edge.origin, edge.target_issue_id
            )
        })
        .collect::<Vec<_>>()
        .join(" -> ");
    format!("Reading constraint cycle: {description}")
}

pub(crate) fn analyze_cycles(
    snapshot: &Snapshot,
    edges: &BTreeSet<ConstraintEdge>,
) -> (GraphProblem, BTreeSet<i32>) {
    let issue_ids: BTreeSet<i32> = snapshot.issues.iter().map(|issue| issue.issue_id).collect();
    let mut by_source: BTreeMap<i32, Vec<ConstraintEdge>> = BTreeMap::new();
    for edge in edges {
        by_source
            .entry(edge.source_issue_id)
            .or_default()
            .push(edge.clone());
    }
    let thread_by_issue: HashMap<i32, i32> = snapshot
        .issues
        .iter()
        .map(|issue| (issue.issue_id, issue.thread_id))
        .collect();
    let mut problem = GraphProblem::default();
    for component in cyclic_components(&issue_ids, edges) {
        let members: HashSet<i32> = component.iter().copied().collect();
        let start = component.iter().copied().min().unwrap_or_default();
        for edge in edges {
            if members.contains(&edge.source_issue_id) && members.contains(&edge.target_issue_id) {
                problem.affected_edges.push(edge.clone());
                if let Some(list_id) = edge.list_id {
                    problem.affected_list_ids.insert(list_id);
                }
            }
        }
        let cycle = cycle_path(start, &members, &by_source)
            .or_else(|| {
                edges
                    .iter()
                    .find(|edge| {
                        edge.source_issue_id == edge.target_issue_id
                            && members.contains(&edge.source_issue_id)
                    })
                    .map(|edge| vec![edge.clone()])
            })
            .unwrap_or_default();
        for issue_id in &component {
            problem.cyclic_issue_ids.insert(*issue_id);
            if let Some(thread_id) = thread_by_issue.get(issue_id) {
                problem.affected_thread_ids.insert(*thread_id);
            }
        }
        for edge in &cycle {
            if let Some(list_id) = edge.list_id {
                problem.affected_list_ids.insert(list_id);
            }
        }
        if !cycle.is_empty() {
            problem.cycles.push(GraphCycle {
                message: cycle_message(&cycle),
                edges: cycle,
            });
        }
    }
    problem
        .cycles
        .sort_by(|left, right| left.message.cmp(&right.message));
    let cyclic = problem.cyclic_issue_ids.clone();
    (problem, cyclic)
}

pub(crate) fn topological_order(
    snapshot: &Snapshot,
    edges: &BTreeSet<ConstraintEdge>,
    excluded: &BTreeSet<i32>,
) -> Option<Vec<i32>> {
    let mut adjacency: BTreeMap<i32, Vec<&ConstraintEdge>> = snapshot
        .issues
        .iter()
        .filter(|issue| !excluded.contains(&issue.issue_id))
        .map(|issue| (issue.issue_id, vec![]))
        .collect();
    let mut indegree: BTreeMap<i32, usize> = adjacency.keys().map(|id| (*id, 0)).collect();
    for edge in edges {
        if excluded.contains(&edge.source_issue_id) || excluded.contains(&edge.target_issue_id) {
            continue;
        }
        adjacency.get_mut(&edge.source_issue_id)?.push(edge);
        *indegree.get_mut(&edge.target_issue_id)? += 1;
    }
    let mut ready: BinaryHeap<_> = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(&id, _)| Reverse(id))
        .collect();
    let mut ordered = Vec::with_capacity(adjacency.len());
    while let Some(Reverse(id)) = ready.pop() {
        ordered.push(id);
        for edge in &adjacency[&id] {
            let degree = indegree.get_mut(&edge.target_issue_id)?;
            *degree -= 1;
            if *degree == 0 {
                ready.push(Reverse(edge.target_issue_id));
            }
        }
    }
    (ordered.len() == adjacency.len()).then_some(ordered)
}
