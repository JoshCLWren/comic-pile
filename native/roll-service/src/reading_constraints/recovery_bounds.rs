//! Bounded reading-graph recovery analysis.
//!
//! Cycle isolation is the expensive diagnostic path: it runs only after the
//! canonical validator has already reported a persisted cycle. Every phase
//! here — adjacency construction, SCC traversal, per-cycle path search and
//! affected-edge collection — stops at a hard work budget *before*
//! materializing the collections the response reports, instead of building
//! the complete graph problem and truncating it in projection. Reported
//! collections keep the response contract (8 cycles, 40 affected edges, 40
//! reported ids per affected collection); the cyclic set used for
//! eligibility containment is returned separately and is not capped by the
//! reporting budgets. When a traversal budget is exhausted the analysis
//! reports `analysis_truncated` and containment degrades fail-closed: no
//! residual/topological recomputation over the full snapshot runs, the
//! topological order is empty, and no frontier is eligible until the cycle
//! is repaired. Over-exclusion is safe; under-exclusion would admit cyclic
//! issues, so a partial exact set is never guessed from a partial scan.
//!
//! The `MAX_REPORTED_*` / `MAX_REPAIR_OPTIONS` constants below are the one
//! canonical set of recovery/reporting budgets. Projection
//! (`reading_graph::project`) and the frontier audit consume them through
//! `reading_constraints` re-exports instead of duplicating literals that
//! could drift.
use super::{ConstraintEdge, GraphCycle, GraphProblem, Issue, Snapshot};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Reported cycles stored by one analysis; the projection cap.
pub(crate) const MAX_REPORTED_CYCLES: usize = 8;
/// Stored/reported affected edges built by one analysis; the repair scan cap.
pub(crate) const MAX_REPORTED_EDGES: usize = 40;
/// Reported ids per affected collection (lists, threads, cyclic issues).
pub(crate) const MAX_REPORTED_IDS: usize = 40;
/// Repair options reported for one graph problem.
pub(crate) const MAX_REPAIR_OPTIONS: usize = 16;
/// Hard cap on nodes the SCC traversal visits in one analysis.
pub(crate) const MAX_ANALYSIS_NODES_VISITED: usize = 8192;
/// Hard cap on edges examined across all analysis phases in one analysis.
pub(crate) const MAX_ANALYSIS_EDGES_FOLLOWED: usize = 32768;
/// Hard cap on edge examinations while searching for one concrete cycle.
pub(crate) const MAX_CYCLE_PATH_STEPS: usize = 4096;
/// Upstream snapshot materialization budgets (SQL `LIMIT`s + loader counts).
/// Derived from the analysis budgets above with checked arithmetic in const
/// form, so the snapshot cap, graph materialization cap and recovery caps
/// cannot drift apart: a snapshot at these bounds is the largest graph the
/// canonical validator may materialize, and the SCC recovery caps remain
/// the smaller diagnostic-traversal budgets inside it.
pub(crate) const MAX_SNAPSHOT_ISSUES: usize = MAX_ANALYSIS_NODES_VISITED.saturating_mul(4);
pub(crate) const MAX_SNAPSHOT_THREADS: usize = MAX_SNAPSHOT_ISSUES;
pub(crate) const MAX_SNAPSHOT_LISTS: usize = MAX_ANALYSIS_NODES_VISITED;
pub(crate) const MAX_SNAPSHOT_ENTRIES: usize = MAX_ANALYSIS_EDGES_FOLLOWED;
pub(crate) const MAX_SNAPSHOT_PREREQUISITES: usize = MAX_ANALYSIS_EDGES_FOLLOWED;
pub(crate) const MAX_SNAPSHOT_EVIDENCE: usize = MAX_ANALYSIS_EDGES_FOLLOWED;
pub(crate) const MAX_SNAPSHOT_OVERLAPS: usize = MAX_ANALYSIS_NODES_VISITED;
pub(crate) const MAX_SNAPSHOT_EXCLUSIONS: usize = MAX_ANALYSIS_EDGES_FOLLOWED;
pub(crate) const MAX_SNAPSHOT_ISSUE_VOLUMES: usize = MAX_ANALYSIS_EDGES_FOLLOWED;
pub(crate) const MAX_SNAPSHOT_TAG_HITS: usize = MAX_ANALYSIS_EDGES_FOLLOWED;
/// Checked total of every per-collection snapshot cap above.
pub(crate) const MAX_SNAPSHOT_ROWS: usize = MAX_SNAPSHOT_THREADS
    .saturating_add(MAX_SNAPSHOT_ISSUES)
    .saturating_add(MAX_SNAPSHOT_LISTS)
    .saturating_add(MAX_SNAPSHOT_ENTRIES)
    .saturating_add(MAX_SNAPSHOT_PREREQUISITES)
    .saturating_add(MAX_SNAPSHOT_EVIDENCE)
    .saturating_add(MAX_SNAPSHOT_OVERLAPS)
    .saturating_add(MAX_SNAPSHOT_EXCLUSIONS)
    .saturating_add(MAX_SNAPSHOT_ISSUE_VOLUMES)
    .saturating_add(MAX_SNAPSHOT_TAG_HITS);
/// Largest issue set the canonical validator may materialize.
pub(crate) const MAX_GRAPH_ISSUES: usize = MAX_SNAPSHOT_ISSUES;
/// Largest edge set constraint construction / canonical validation may
/// materialize before the bounded recovery analysis runs.
pub(crate) const MAX_GRAPH_EDGES: usize = MAX_ANALYSIS_EDGES_FOLLOWED.saturating_mul(4);
/// Contract message for an over-budget graph/snapshot (never a silent load).
pub(crate) const GRAPH_BUDGET_EXCEEDED_MESSAGE: &str =
    "Reading graph exceeds the bounded analysis budget";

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
    pub(super) fn visit_node(&mut self) -> bool {
        if self.nodes_visited >= MAX_ANALYSIS_NODES_VISITED {
            self.truncated = true;
            return false;
        }
        self.nodes_visited = self.nodes_visited.saturating_add(1);
        true
    }

    pub(super) fn follow_edge(&mut self) -> bool {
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

/// Checked counters for upstream graph materialization (snapshot-derived
/// edge construction and canonical validation). Charges are taken before
/// the caller allocates or inserts further, at [`MAX_GRAPH_ISSUES`] nodes
/// and [`MAX_GRAPH_EDGES`] edges; exhaustion is reported to the caller,
/// which rejects (strict writes) or degrades fail-closed (read containment)
/// instead of materializing the full graph first.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct GraphMaterializationBudget {
    pub(crate) nodes_examined: usize,
    pub(crate) edges_examined: usize,
    pub(crate) truncated: bool,
}

impl GraphMaterializationBudget {
    pub(crate) fn visit_node(&mut self) -> bool {
        if self.nodes_examined >= MAX_GRAPH_ISSUES {
            self.truncated = true;
            return false;
        }
        self.nodes_examined = self.nodes_examined.saturating_add(1);
        true
    }

    pub(crate) fn follow_edge(&mut self) -> bool {
        if self.edges_examined >= MAX_GRAPH_EDGES {
            self.truncated = true;
            return false;
        }
        self.edges_examined = self.edges_examined.saturating_add(1);
        true
    }
}

pub(crate) fn bounded_capacity(len: usize, cap: usize) -> usize {
    len.min(cap)
}

/// Strongly connected components, including single-node self-loops.
///
/// Adjacency is built only from edges the budget admits, capacities are
/// clamped to the budget before allocation, and both DFS passes stop the
/// moment the budget is exhausted (the caller then falls back to the
/// residual set, so partial components are never treated as exact).
fn cyclic_components(
    issues: &[Issue],
    edges: &BTreeSet<ConstraintEdge>,
    budget: &mut AnalysisBudget,
) -> Vec<Vec<i32>> {
    let node_capacity = bounded_capacity(issues.len(), MAX_ANALYSIS_NODES_VISITED);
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
    'first_pass: for issue in issues {
        let start = issue.issue_id;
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

/// Analyze a persisted cyclic graph under fixed traversal budgets.
///
/// Returns the bounded reported problem, the cyclic exclusion set for
/// eligibility containment, and the affected-thread set. The reported
/// problem stores at most [`MAX_REPORTED_CYCLES`] cycles,
/// [`MAX_REPORTED_EDGES`] affected edges and [`MAX_REPORTED_IDS`] ids per
/// reported collection; collection stops at those caps during the analysis,
/// not in projection. When a budget is exhausted the returned sets are the
/// partial sets collected before exhaustion and `analysis_truncated` is
/// set: containment then degrades fail-closed (see module docs) instead of
/// rescanning the full snapshot for a residual set.
pub(super) fn analyze_cycles(
    snapshot: &Snapshot,
    edges: &BTreeSet<ConstraintEdge>,
) -> (GraphProblem, BTreeSet<i32>, BTreeSet<i32>) {
    let mut budget = AnalysisBudget::default();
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
    let components = cyclic_components(&snapshot.issues, edges, &mut budget);
    // Thread lookup is built only for component members (bounded by the
    // SCC visit budget) and every snapshot issue examined while building
    // it is charged to the same node budget, so an oversized snapshot
    // stops the scan at the cap instead of materializing a full map.
    let member_set: HashSet<i32> = components
        .iter()
        .flat_map(|component| component.iter().copied())
        .collect();
    let mut thread_by_issue: HashMap<i32, i32> = HashMap::with_capacity(bounded_capacity(
        member_set.len(),
        MAX_ANALYSIS_NODES_VISITED,
    ));
    for issue in &snapshot.issues {
        if !budget.visit_node() {
            break;
        }
        if member_set.contains(&issue.issue_id) {
            thread_by_issue.insert(issue.issue_id, issue.thread_id);
        }
    }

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
                    problem
                        .cyclic_edge_pairs
                        .insert((edge.source_issue_id, edge.target_issue_id));
                    if problem.affected_edges.len() < MAX_REPORTED_EDGES {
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
        if !cycle.is_empty() && problem.cycles.len() < MAX_REPORTED_CYCLES {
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

    // Truncated or exact, the reported collections are taken (not
    // collected-then-trimmed) at the reporting cap from the bounded sets
    // above. On truncation those sets are partial by construction and the
    // caller degrades fail-closed; no residual recomputation runs here.
    problem.cyclic_issue_ids = exclusion.iter().take(MAX_REPORTED_IDS).copied().collect();
    problem.affected_thread_ids = affected_threads_full
        .iter()
        .take(MAX_REPORTED_IDS)
        .copied()
        .collect();
    problem.affected_list_ids = affected_lists_full
        .iter()
        .take(MAX_REPORTED_IDS)
        .copied()
        .collect();
    problem.analysis_nodes_visited = budget.nodes_visited;
    problem.analysis_edges_followed = budget.edges_followed;
    problem.analysis_truncated = budget.truncated;
    (problem, exclusion, affected_threads_full)
}
