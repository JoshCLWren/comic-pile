//! Bounded reading-graph recovery analysis.
//!
//! Cycle isolation is the expensive diagnostic path: it runs only after the
//! canonical validator has already reported a persisted cycle. Every phase
//! here — adjacency construction, SCC traversal, per-cycle path search and
//! affected-edge collection — stops at a hard work budget *before*
//! materializing the collections the response reports, instead of building
//! the complete graph problem and truncating it in projection. Reported
//! collections keep the response contract (8 cycles, 40 affected edges, 40
//! reported ids per affected collection); the full cyclic set used for
//! eligibility containment is returned separately and is not capped by the
//! reporting budgets. When a traversal budget is exhausted the analysis
//! reports `analysis_truncated` and containment falls back to the
//! Kahn-residual set (see `residual_nodes`), so an oversized cyclic graph
//! still isolates exactly the unorderable issues instead of failing open.
use super::{ConstraintEdge, GraphCycle, GraphProblem, Snapshot};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Reported cycles stored by one analysis, matching the projection cap.
pub(crate) const MAX_RECOVERY_CYCLES: usize = 8;
/// Stored affected edges built by one analysis, matching the repair scan cap.
pub(crate) const MAX_RECOVERY_AFFECTED_EDGES: usize = 40;
/// Reported ids per affected collection (lists, threads, cyclic issues).
pub(crate) const MAX_RECOVERY_REPORTED_IDS: usize = 40;
/// Hard cap on nodes the SCC traversal visits in one analysis.
pub(crate) const MAX_ANALYSIS_NODES_VISITED: usize = 8192;
/// Hard cap on edges examined across all analysis phases in one analysis.
pub(crate) const MAX_ANALYSIS_EDGES_FOLLOWED: usize = 32768;
/// Hard cap on edge examinations while searching for one concrete cycle.
const MAX_CYCLE_PATH_STEPS: usize = 4096;

/// Checked work counters for one recovery analysis. Each increment is
/// bounds-checked before the caller allocates or loops further, so a
/// stored graph of any size costs at most the budget, never the graph.
#[derive(Debug, Default)]
pub(crate) struct AnalysisBudget {
    pub(crate) nodes_visited: usize,
    pub(crate) edges_followed: usize,
    pub(crate) truncated: bool,
}

impl AnalysisBudget {
    fn visit_node(&mut self) -> bool {
        if self.nodes_visited >= MAX_ANALYSIS_NODES_VISITED {
            self.truncated = true;
            return false;
        }
        self.nodes_visited = self.nodes_visited.saturating_add(1);
        true
    }

    fn follow_edge(&mut self) -> bool {
        if self.edges_followed >= MAX_ANALYSIS_EDGES_FOLLOWED {
            self.truncated = true;
            return false;
        }
        self.edges_followed = self.edges_followed.saturating_add(1);
        true
    }

    fn exhausted(&self) -> bool {
        self.truncated
    }
}

fn bounded_capacity(len: usize, cap: usize) -> usize {
    len.min(cap)
}

/// Strongly connected components, including single-node self-loops.
///
/// Adjacency is built only from edges the budget admits, capacities are
/// clamped to the budget before allocation, and both DFS passes stop the
/// moment the budget is exhausted (the caller then falls back to the
/// residual set, so partial components are never treated as exact).
fn cyclic_components(
    issue_ids: &BTreeSet<i32>,
    edges: &BTreeSet<ConstraintEdge>,
    budget: &mut AnalysisBudget,
) -> Vec<Vec<i32>> {
    let node_capacity = bounded_capacity(issue_ids.len(), MAX_ANALYSIS_NODES_VISITED);
    let mut adjacency: HashMap<i32, Vec<i32>> = HashMap::with_capacity(node_capacity);
    let mut reverse: HashMap<i32, Vec<i32>> = HashMap::with_capacity(node_capacity);
    let mut self_loops: HashSet<i32> = HashSet::new();
    for edge in edges {
        if !budget.follow_edge() {
            break;
        }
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

    let mut visited: HashSet<i32> = HashSet::with_capacity(node_capacity);
    let mut finish: Vec<i32> = Vec::with_capacity(node_capacity);
    'first_pass: for &start in issue_ids {
        if visited.contains(&start) {
            continue;
        }
        if !budget.visit_node() {
            break;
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
            if let Some(neighbors) = adjacency.get(&node) {
                for &next in neighbors.iter().rev() {
                    if visited.contains(&next) {
                        continue;
                    }
                    if !budget.follow_edge() || !budget.visit_node() {
                        break 'first_pass;
                    }
                    stack.push((next, false));
                }
            }
        }
    }

    let mut assigned: HashSet<i32> =
        HashSet::with_capacity(bounded_capacity(finish.len(), MAX_ANALYSIS_NODES_VISITED));
    let mut components = vec![];
    'second_pass: for &start in finish.iter().rev() {
        if !assigned.insert(start) {
            continue;
        }
        let mut component = vec![];
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            component.push(node);
            if let Some(neighbors) = reverse.get(&node) {
                for &next in neighbors {
                    if assigned.insert(next) {
                        if !budget.visit_node() {
                            break 'second_pass;
                        }
                        stack.push(next);
                    }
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

/// Find one concrete cycle through `start` inside its strongly connected
/// component, examining at most [`MAX_CYCLE_PATH_STEPS`] edges.
fn cycle_path(
    start: i32,
    component: &HashSet<i32>,
    by_source: &BTreeMap<i32, Vec<ConstraintEdge>>,
) -> Option<Vec<ConstraintEdge>> {
    let mut steps = 0usize;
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
        steps = steps.saturating_add(1);
        if steps > MAX_CYCLE_PATH_STEPS {
            return None;
        }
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

fn cycle_message(edges: &[ConstraintEdge]) -> String {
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

/// Nodes Kahn pruning cannot order: every issue in or downstream of a
/// cycle. Used only when the SCC budget is exhausted, where exact
/// components are unavailable but containment must still exclude precisely
/// the unorderable set. Over-exclusion is safe (affected threads stay
/// blocked until repair); under-exclusion would be a correctness bug.
fn residual_nodes(snapshot: &Snapshot, edges: &BTreeSet<ConstraintEdge>) -> BTreeSet<i32> {
    let mut indegree: HashMap<i32, usize> = snapshot
        .issues
        .iter()
        .map(|issue| (issue.issue_id, 0))
        .collect();
    let mut outgoing: HashMap<i32, Vec<i32>> = HashMap::new();
    for edge in edges {
        if let Some(degree) = indegree.get_mut(&edge.target_issue_id) {
            *degree = degree.saturating_add(1);
        }
        outgoing
            .entry(edge.source_issue_id)
            .or_default()
            .push(edge.target_issue_id);
    }
    let mut ready: Vec<i32> = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(id, _)| *id)
        .collect();
    let mut removed: HashSet<i32> = HashSet::new();
    while let Some(id) = ready.pop() {
        if !removed.insert(id) {
            continue;
        }
        if let Some(targets) = outgoing.get(&id) {
            for &target in targets {
                if let Some(degree) = indegree.get_mut(&target) {
                    *degree = degree.saturating_sub(1);
                    if *degree == 0 {
                        ready.push(target);
                    }
                }
            }
        }
    }
    indegree
        .iter()
        .filter(|(id, _)| !removed.contains(id))
        .map(|(id, _)| *id)
        .collect()
}

/// Analyze a persisted cyclic graph under fixed traversal budgets.
///
/// Returns the bounded reported problem, the full cyclic exclusion set for
/// eligibility containment, and the full affected-thread set. The reported
/// problem stores at most [`MAX_RECOVERY_CYCLES`] cycles,
/// [`MAX_RECOVERY_AFFECTED_EDGES`] affected edges and
/// [`MAX_RECOVERY_REPORTED_IDS`] ids per reported collection; collection
/// stops at those caps during the analysis, not in projection.
pub(super) fn analyze_cycles(
    snapshot: &Snapshot,
    edges: &BTreeSet<ConstraintEdge>,
) -> (GraphProblem, BTreeSet<i32>, BTreeSet<i32>) {
    let mut budget = AnalysisBudget::default();
    let issue_ids: BTreeSet<i32> = snapshot.issues.iter().map(|issue| issue.issue_id).collect();
    let mut by_source: BTreeMap<i32, Vec<ConstraintEdge>> = BTreeMap::new();
    for edge in edges {
        if !budget.follow_edge() {
            break;
        }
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
    let components = cyclic_components(&issue_ids, edges, &mut budget);

    let mut problem = GraphProblem::default();
    let mut exclusion: BTreeSet<i32> = BTreeSet::new();
    let mut affected_threads_full: BTreeSet<i32> = BTreeSet::new();
    let mut affected_lists_full: BTreeSet<i32> = BTreeSet::new();
    for component in &components {
        let members: HashSet<i32> = component.iter().copied().collect();
        let start = component.iter().copied().min().unwrap_or_default();
        // Affected edges come from members' outgoing edges only, never a
        // scan of every stored edge per component. Storage stops at the
        // cap; examination itself stays inside the shared edge budget.
        for node in component {
            let Some(outgoing) = by_source.get(node) else {
                continue;
            };
            for edge in outgoing {
                if !budget.follow_edge() {
                    break;
                }
                if members.contains(&edge.target_issue_id) {
                    if problem.affected_edges.len() < MAX_RECOVERY_AFFECTED_EDGES {
                        problem.affected_edges.push(edge.clone());
                    }
                    if let Some(list_id) = edge.list_id {
                        affected_lists_full.insert(list_id);
                    }
                }
            }
            if budget.exhausted() {
                break;
            }
        }
        let cycle = cycle_path(start, &members, &by_source)
            .or_else(|| {
                component.iter().find_map(|issue_id| {
                    by_source
                        .get(issue_id)
                        .and_then(|outgoing| {
                            outgoing
                                .iter()
                                .find(|edge| edge.source_issue_id == edge.target_issue_id)
                        })
                        .cloned()
                        .map(|edge| vec![edge])
                })
            })
            .unwrap_or_default();
        exclusion.extend(component.iter().copied());
        for issue_id in component {
            if let Some(thread_id) = thread_by_issue.get(issue_id) {
                affected_threads_full.insert(*thread_id);
            }
        }
        for edge in &cycle {
            if let Some(list_id) = edge.list_id {
                affected_lists_full.insert(list_id);
            }
        }
        if !cycle.is_empty() && problem.cycles.len() < MAX_RECOVERY_CYCLES {
            problem.cycles.push(GraphCycle {
                message: cycle_message(&cycle),
                edges: cycle,
            });
        }
        if budget.exhausted() {
            break;
        }
    }
    problem
        .cycles
        .sort_by(|left, right| left.message.cmp(&right.message));

    if budget.truncated {
        let residual = residual_nodes(snapshot, edges);
        let residual_threads: BTreeSet<i32> = residual
            .iter()
            .filter_map(|issue_id| thread_by_issue.get(issue_id).copied())
            .collect();
        problem.cyclic_issue_ids = residual
            .iter()
            .take(MAX_RECOVERY_REPORTED_IDS)
            .copied()
            .collect();
        problem.affected_thread_ids = residual_threads
            .iter()
            .take(MAX_RECOVERY_REPORTED_IDS)
            .copied()
            .collect();
        problem.affected_list_ids = affected_lists_full
            .iter()
            .take(MAX_RECOVERY_REPORTED_IDS)
            .copied()
            .collect();
        problem.analysis_nodes_visited = budget.nodes_visited;
        problem.analysis_edges_followed = budget.edges_followed;
        problem.analysis_truncated = true;
        return (problem, residual, residual_threads);
    }

    problem.cyclic_issue_ids = exclusion
        .iter()
        .take(MAX_RECOVERY_REPORTED_IDS)
        .copied()
        .collect();
    problem.affected_thread_ids = affected_threads_full
        .iter()
        .take(MAX_RECOVERY_REPORTED_IDS)
        .copied()
        .collect();
    problem.affected_list_ids = affected_lists_full
        .iter()
        .take(MAX_RECOVERY_REPORTED_IDS)
        .copied()
        .collect();
    problem.analysis_nodes_visited = budget.nodes_visited;
    problem.analysis_edges_followed = budget.edges_followed;
    (problem, exclusion, affected_threads_full)
}
