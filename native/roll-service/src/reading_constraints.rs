//! Pure global stored-constraint validation, including read and excluded issues.
use crate::option_inputs::OptionInputs;
use serde::{Deserialize, Serialize};

mod edge_build;
pub(crate) mod recovery_bounds;
use edge_build::{constraint_edges_bounded, inputs_exceed_graph_budget, EdgeBuildError};
pub(crate) use recovery_bounds::{
    GRAPH_BUDGET_EXCEEDED_MESSAGE, MAX_GRAPH_EDGES, MAX_GRAPH_ISSUES, MAX_REPAIR_OPTIONS,
    MAX_REPORTED_CYCLES, MAX_REPORTED_EDGES, MAX_REPORTED_IDS, MAX_SNAPSHOT_ENTRIES,
    MAX_SNAPSHOT_EVIDENCE, MAX_SNAPSHOT_EXCLUSIONS, MAX_SNAPSHOT_ISSUES,
    MAX_SNAPSHOT_ISSUE_VOLUMES, MAX_SNAPSHOT_LISTS, MAX_SNAPSHOT_OVERLAPS,
    MAX_SNAPSHOT_PREREQUISITES, MAX_SNAPSHOT_ROWS, MAX_SNAPSHOT_TAG_HITS, MAX_SNAPSHOT_THREADS,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet},
};

#[derive(Debug, Deserialize, Serialize)]
pub struct Thread {
    pub thread_id: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub comicvine_volume_id: Option<String>,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Issue {
    pub issue_id: i32,
    pub thread_id: i32,
    pub position: i32,
    #[serde(default)]
    pub status: String,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Entry {
    pub issue_id: i32,
    #[serde(default = "none_gate")]
    pub gate: String,
    #[serde(default)]
    pub skipped: bool,
}
fn none_gate() -> String {
    "none".into()
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Overlap {
    pub continuing_volume_id: String,
    pub waiting_volume_id: String,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct List {
    pub list_id: i32,
    pub mode: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub overlap_decisions: Vec<Overlap>,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Prerequisite {
    pub prerequisite_id: i32,
    pub source_issue_id: i32,
    pub target_issue_id: i32,
    pub origin: String,
    #[serde(default)]
    pub provenance: Vec<String>,
}
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Snapshot {
    #[serde(default)]
    pub threads: Vec<Thread>,
    #[serde(default)]
    pub issues: Vec<Issue>,
    #[serde(default)]
    pub lists: Vec<List>,
    #[serde(default)]
    pub prerequisites: Vec<Prerequisite>,
    #[serde(default)]
    pub excluded_issue_ids: BTreeSet<i32>,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ConstraintEdge {
    pub source_issue_id: i32,
    pub target_issue_id: i32,
    pub origin: String,
    pub prerequisite_origin: Option<String>,
    pub provenance: Vec<String>,
    /// Owning Reading List for list-ordered edges, so projection never parses a name.
    /// Internal plumbing only: the Python cycle-error contract has no such field.
    #[serde(skip)]
    pub list_id: Option<i32>,
}
impl ConstraintEdge {
    fn new(a: i32, b: i32, origin: &str) -> Self {
        Self {
            source_issue_id: a,
            target_issue_id: b,
            origin: origin.into(),
            prerequisite_origin: None,
            provenance: vec![],
            list_id: None,
        }
    }
    fn in_list(a: i32, b: i32, origin: &str, list_id: i32) -> Self {
        Self {
            list_id: Some(list_id),
            ..Self::new(a, b, origin)
        }
    }
}
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValidationError {
    InvalidSnapshot {
        message: String,
    },
    Cycle {
        message: String,
        edges: Vec<ConstraintEdge>,
    },
}

/// Concrete unread requirements and their stable list or prerequisite origin.
/// Mirrors Python's reading_list_evaluator.Blocker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocker {
    pub kind: String,
    pub list_id: Option<i32>,
    pub waiting_on_issue_ids: Vec<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate_issue_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prerequisite_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default)]
    pub provenance: Vec<String>,
    /// Exact reader-entered on-sale day (`YYYY-MM-DD`) when this blocker is a
    /// future-release gate. Present only for `kind == "release_date"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
}

/// An active Thread's derived frontier and every applicable restriction.
/// Mirrors Python's reading_list_evaluator.ThreadEligibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadEligibility {
    pub thread_id: i32,
    pub next_issue_id: Option<i32>,
    pub eligible: bool,
    pub blockers: Vec<Blocker>,
}

fn invalid(message: impl Into<String>) -> ValidationError {
    ValidationError::InvalidSnapshot {
        message: message.into(),
    }
}

/// Reader-authored and unknown-historical prerequisites carry execution authority. Converted rows stay in the database as audit data, but they must never enter the canonical evaluator or its cycle validator.
/// Unknown historical prerequisites (origin NULL in storage, represented as "unknown") stay enforced without fabricated reader origins.
fn authoritative_prerequisites(snapshot: &Snapshot) -> impl Iterator<Item = &Prerequisite> + '_ {
    snapshot
        .prerequisites
        .iter()
        .filter(|prerequisite| matches!(prerequisite.origin.as_str(), "reader" | "unknown"))
}

impl Snapshot {
    /// Preserve every authoritative owner-scoped constraint. Names default to stable
    /// numeric labels. Converted and legacy-generated prerequisites are audit data and
    /// are excluded here so they cannot reach evaluation or cycle validation.
    pub fn from_inputs(inputs: &OptionInputs, names: &BTreeMap<i32, String>) -> Self {
        Self {
            threads: inputs
                .core
                .threads
                .iter()
                .map(|t| Thread {
                    thread_id: t.id,
                    name: t.title.clone(),
                    comicvine_volume_id: inputs.thread_volumes.get(&t.id).cloned(),
                })
                .collect(),
            issues: inputs
                .core
                .issues
                .iter()
                .map(|i| Issue {
                    issue_id: i.id,
                    thread_id: i.thread_id,
                    position: i.position,
                    status: i.status.clone(),
                })
                .collect(),
            lists: inputs
                .lists
                .iter()
                .map(|l| List {
                    list_id: l.list_id,
                    mode: l.mode.clone(),
                    name: names.get(&l.list_id).cloned().unwrap_or_default(),
                    entries: l
                        .entries
                        .iter()
                        .map(|e| Entry {
                            issue_id: e.issue_id,
                            gate: e.gate.clone(),
                            skipped: e.skipped,
                        })
                        .collect(),
                    overlap_decisions: l
                        .overlap_decisions
                        .iter()
                        .map(|d| Overlap {
                            continuing_volume_id: d.continuing_volume_id.clone(),
                            waiting_volume_id: d.waiting_volume_id.clone(),
                        })
                        .collect(),
                })
                .collect(),
            prerequisites: inputs
                .prerequisites
                .iter()
                .filter(|p| matches!(p.origin.as_str(), "reader" | "unknown"))
                .map(|p| Prerequisite {
                    prerequisite_id: p.prerequisite_id,
                    source_issue_id: p.source_issue_id,
                    target_issue_id: p.target_issue_id,
                    origin: p.origin.clone(),
                    provenance: p.provenance.clone(),
                })
                .collect(),
            excluded_issue_ids: inputs.excluded_issue_ids.clone(),
        }
    }
    fn check_references(&self) -> Result<(), ValidationError> {
        let threads: HashSet<_> = self.threads.iter().map(|t| t.thread_id).collect();
        let issues: HashSet<_> = self.issues.iter().map(|i| i.issue_id).collect();
        if threads.len() != self.threads.len()
            || issues.len() != self.issues.len()
            || self
                .lists
                .iter()
                .map(|l| l.list_id)
                .collect::<HashSet<_>>()
                .len()
                != self.lists.len()
        {
            return Err(invalid("Duplicate snapshot identity"));
        }
        if self.issues.iter().any(|i| !threads.contains(&i.thread_id)) {
            return Err(invalid("Issue references a missing Thread"));
        }
        let mut referenced = self.excluded_issue_ids.clone();
        for l in &self.lists {
            if !matches!(l.mode.as_str(), "strict" | "loose" | "unordered") {
                return Err(invalid(format!("Unknown list mode: {}", l.mode)));
            }
            if l.entries
                .iter()
                .map(|e| e.issue_id)
                .collect::<HashSet<_>>()
                .len()
                != l.entries.len()
            {
                return Err(invalid(format!("Duplicate issue in list {}", l.list_id)));
            }
            if l.entries
                .iter()
                .any(|e| !matches!(e.gate.as_str(), "none" | "hold" | "after_previous"))
            {
                return Err(invalid(format!("Unknown gate in list {}", l.list_id)));
            }
            let mut decisions = HashSet::new();
            for d in &l.overlap_decisions {
                if d.continuing_volume_id.is_empty() || d.waiting_volume_id.is_empty() {
                    return Err(invalid("Overlap decision requires both volume identities"));
                }
                if d.continuing_volume_id == d.waiting_volume_id {
                    return Err(invalid(
                        "Overlap decision cannot exempt a volume from itself",
                    ));
                }
                if !decisions.insert((&d.continuing_volume_id, &d.waiting_volume_id)) {
                    return Err(invalid(format!(
                        "Duplicate overlap decision in list {}",
                        l.list_id
                    )));
                }
            }
            referenced.extend(l.entries.iter().map(|e| e.issue_id));
        }
        for p in &self.prerequisites {
            if !matches!(p.origin.as_str(), "reader" | "converted" | "unknown") {
                return Err(invalid(format!(
                    "Unknown prerequisite origin: {}",
                    p.origin
                )));
            }
        }
        let mut authoritative_ids = HashSet::new();
        for p in authoritative_prerequisites(self) {
            if !authoritative_ids.insert(p.prerequisite_id) {
                return Err(invalid("Duplicate snapshot identity"));
            }
            referenced.extend([p.source_issue_id, p.target_issue_id]);
        }
        let missing: Vec<_> = referenced
            .into_iter()
            .filter(|id| !issues.contains(id))
            .collect();
        if !missing.is_empty() {
            return Err(invalid(format!(
                "Snapshot is missing referenced issues: {missing:?}"
            )));
        }
        // Excluded prerequisite sources no longer strand the snapshot: #6744 bypasses abandoned unread nodes in `constraint_edges`.
        Ok(())
    }
}
fn label(name: &str, id: i32) -> String {
    if name.trim().is_empty() {
        format!("#{id}")
    } else {
        name.trim().into()
    }
}
/// Exact Python ordering rules with iterative topological sort and cycle traversal.
///
/// The edge set is materialized under [`recovery_bounds::GraphMaterializationBudget`]:
/// lengths are pre-checked before any allocation, and every issue/entry/edge
/// examination is charged before the corresponding insert, so an over-budget
/// graph stops at the cap instead of building the full adjacency first.
pub(crate) fn constraint_edges(
    snapshot: &Snapshot,
) -> Result<BTreeSet<ConstraintEdge>, ValidationError> {
    constraint_edges_for_order(snapshot, None)
}

fn constraint_edges_for_order(
    snapshot: &Snapshot,
    requested_order: Option<i32>,
) -> Result<BTreeSet<ConstraintEdge>, ValidationError> {
    let mut budget = recovery_bounds::GraphMaterializationBudget::default();
    constraint_edges_bounded(snapshot, requested_order, &mut budget).map_err(|error| match error {
        EdgeBuildError::Budget(_) => invalid(GRAPH_BUDGET_EXCEEDED_MESSAGE),
        EdgeBuildError::Invalid(error) => error,
    })
}
pub fn validate(snapshot: &Snapshot) -> Result<Vec<i32>, ValidationError> {
    let edges = constraint_edges(snapshot)?;
    validate_with_edges(snapshot, &edges)
}

/// [`validate`] over an already-built edge set, so read-path containment
/// does not materialize the same constraint edges twice in one request.
///
/// Bounded before allocation: issue/edge counts are pre-checked against
/// the canonical graph budgets (checked lengths, O(1)) and every adjacency
/// build, Kahn and residual-DFS examination is charged with saturating
/// arithmetic, so an over-budget graph is a contract rejection here —
/// never a full adjacency/indegree/residual materialization first.
fn validate_with_edges(
    snapshot: &Snapshot,
    edges: &BTreeSet<ConstraintEdge>,
) -> Result<Vec<i32>, ValidationError> {
    if snapshot.issues.len() > MAX_GRAPH_ISSUES || edges.len() > MAX_GRAPH_EDGES {
        return Err(invalid(GRAPH_BUDGET_EXCEEDED_MESSAGE));
    }
    let mut examined_edges = 0usize;
    let mut adjacency: BTreeMap<i32, Vec<ConstraintEdge>> = snapshot
        .issues
        .iter()
        .map(|i| (i.issue_id, vec![]))
        .collect();
    let mut indegree: HashMap<i32, usize> =
        snapshot.issues.iter().map(|i| (i.issue_id, 0)).collect();
    for edge in edges.iter().cloned() {
        examined_edges = examined_edges.saturating_add(1);
        if examined_edges > MAX_GRAPH_EDGES {
            return Err(invalid(GRAPH_BUDGET_EXCEEDED_MESSAGE));
        }
        let Some(degree) = indegree.get_mut(&edge.target_issue_id) else {
            return Err(invalid("Constraint edge targets an unknown issue"));
        };
        *degree += 1;
        let Some(outgoing) = adjacency.get_mut(&edge.source_issue_id) else {
            return Err(invalid("Constraint edge sources an unknown issue"));
        };
        outgoing.push(edge);
    }
    let mut ready: BinaryHeap<_> = indegree
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(&id, _)| Reverse(id))
        .collect();
    let mut ordered = Vec::with_capacity(recovery_bounds::bounded_capacity(
        adjacency.len(),
        MAX_GRAPH_ISSUES,
    ));
    while let Some(Reverse(id)) = ready.pop() {
        ordered.push(id);
        for edge in &adjacency[&id] {
            examined_edges = examined_edges.saturating_add(1);
            if examined_edges > MAX_GRAPH_EDGES.saturating_mul(2) {
                return Err(invalid(GRAPH_BUDGET_EXCEEDED_MESSAGE));
            }
            let Some(degree) = indegree.get_mut(&edge.target_issue_id) else {
                return Err(invalid("Constraint edge targets an unknown issue"));
            };
            *degree -= 1;
            if *degree == 0 {
                ready.push(Reverse(edge.target_issue_id));
            }
        }
    }
    if ordered.len() == adjacency.len() {
        return Ok(ordered);
    }
    let residual: BTreeSet<_> = indegree
        .iter()
        .filter(|(_, d)| **d > 0)
        .map(|(&id, _)| id)
        .collect();
    let mut visited = HashSet::new();
    let mut residual_steps = 0usize;
    let residual_step_cap = MAX_GRAPH_EDGES.saturating_add(MAX_GRAPH_ISSUES);
    for &start in &residual {
        if visited.contains(&start) {
            continue;
        }
        let mut active = HashMap::from([(start, 0)]);
        let mut path: Vec<ConstraintEdge> = vec![];
        let mut stack = vec![(start, 0usize)];
        while let Some((node, index)) = stack.last_mut() {
            if let Some(edge) = adjacency[node].get(*index) {
                *index += 1;
                residual_steps = residual_steps.saturating_add(1);
                if residual_steps > residual_step_cap {
                    return Err(invalid(GRAPH_BUDGET_EXCEEDED_MESSAGE));
                }
                let target = edge.target_issue_id;
                if !residual.contains(&target) {
                    continue;
                }
                if let Some(&offset) = active.get(&target) {
                    let mut cycle = path[offset..].to_vec();
                    cycle.push(edge.clone());
                    let description = cycle
                        .iter()
                        .map(|e| {
                            format!(
                                "Issue {} --[{}]--> Issue {}",
                                e.source_issue_id, e.origin, e.target_issue_id
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(" -> ");
                    return Err(ValidationError::Cycle {
                        message: format!("Reading constraint cycle: {description}"),
                        edges: cycle,
                    });
                }
                if !visited.contains(&target) {
                    active.insert(target, path.len() + 1);
                    path.push(edge.clone());
                    stack.push((target, 0));
                }
            } else {
                visited.insert(*node);
                active.remove(node);
                stack.pop();
                path.pop();
            }
        }
    }
    Err(invalid("Residual graph has no cycle"))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EligibleFrontier {
    pub thread_id: i32,
    pub issue_id: i32,
    pub queue_position: i32,
}

/// One active queued Thread's live frontier plus every unsatisfied Reading List
/// edge that targets it. Shared by [`ValidatedReadingInputs::eligible_frontiers`]
/// and the read-only frontier audit (#4198) so both read one frontier authority.
#[derive(Debug, Clone)]
pub struct FrontierBlockers {
    pub thread_id: i32,
    pub issue_id: i32,
    pub queue_position: i32,
    pub unsatisfied: Vec<ConstraintEdge>,
    /// Future on-sale date (`YYYY-MM-DD`) blocking this frontier on the local
    /// release day. Unknown dates are `None` and preserve legacy behavior.
    pub release_date: Option<String>,
}

pub use crate::pool_reason::{pool_reason, PoolReason};

/// Documented release-day timezone policy: on-sale dates are date-only and are
/// compared against the reader's local day in this timezone. America/Chicago is
/// the existing owner/session convention; we never unlock on UTC midnight.
pub const DEFAULT_RELEASE_TIMEZONE: &str = "America/Chicago";

/// True when a reader-entered on-sale date is known and still in the future on
/// the local release day. Unknown/unparseable dates preserve legacy behavior.
pub(crate) fn is_future_release(
    on_sale_date: Option<&str>,
    as_of_date: Option<chrono::NaiveDate>,
) -> bool {
    let Some(raw) = on_sale_date else {
        return false;
    };
    let Ok(on_sale) = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d") else {
        return false;
    };
    let Some(today) = as_of_date else {
        return false;
    };
    on_sale > today
}

pub(crate) fn release_date_blocker(on_sale_date: &str) -> Blocker {
    Blocker {
        kind: "release_date".to_string(),
        list_id: None,
        waiting_on_issue_ids: vec![],
        prerequisite_id: None,
        gate_issue_id: None,
        origin: None,
        provenance: vec![],
        release_date: Some(on_sale_date.to_string()),
    }
}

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
    /// Upstream recovery-analysis work counters (never wire data): nodes
    /// and edges the bounded analyzer examined before stopping. The full
    /// eligibility exclusion set lives on `ValidatedReadingInputs`, not
    /// here; these reported collections stop at their caps in the analyzer.
    #[serde(skip)]
    pub analysis_nodes_visited: usize,
    #[serde(skip)]
    pub analysis_edges_followed: usize,
    #[serde(skip)]
    pub analysis_truncated: bool,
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

/// Topological order over the non-excluded subgraph under the same
/// checked recovery budgets. Construction charges every issue examined
/// and every edge examined (in both the build and the Kahn pruning pass)
/// to `budget`; capacities are clamped by those charges before
/// allocation. Returns `None` when the budget is exhausted (the caller
/// distinguishes that from an invalid graph via `budget.truncated`) or
/// when an edge endpoint is unknown / a cycle remains.
fn topological_order(
    snapshot: &Snapshot,
    edges: &BTreeSet<ConstraintEdge>,
    excluded: &BTreeSet<i32>,
    budget: &mut recovery_bounds::AnalysisBudget,
) -> Option<Vec<i32>> {
    let mut adjacency: BTreeMap<i32, Vec<&ConstraintEdge>> = BTreeMap::new();
    for issue in &snapshot.issues {
        if !budget.visit_node() {
            return None;
        }
        if excluded.contains(&issue.issue_id) {
            continue;
        }
        adjacency.insert(issue.issue_id, vec![]);
    }
    let mut indegree: BTreeMap<i32, usize> = adjacency.keys().map(|id| (*id, 0)).collect();
    for edge in edges {
        if !budget.follow_edge() {
            return None;
        }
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
            if !budget.follow_edge() {
                return None;
            }
            let degree = indegree.get_mut(&edge.target_issue_id)?;
            *degree -= 1;
            if *degree == 0 {
                ready.push(Reverse(edge.target_issue_id));
            }
        }
    }
    (ordered.len() == adjacency.len()).then_some(ordered)
}

/// Only this type may be consumed by future native eligible-candidate projection.
/// Private fields prevent raw/incomplete loader data from masquerading as validated.
pub struct ValidatedReadingInputs {
    inputs: OptionInputs,
    topological_order: Vec<i32>,
    edges: BTreeSet<ConstraintEdge>,
    graph_problem: Option<GraphProblem>,
    /// Full eligibility exclusion set. Unlike the reported
    /// `GraphProblem::cyclic_issue_ids` (capped for response size), this
    /// set is never truncated by a reporting budget.
    cyclic_issue_ids: BTreeSet<i32>,
    /// Full affected-thread set for eligibility isolation, likewise not
    /// truncated by the reported-collection budgets.
    affected_thread_ids: BTreeSet<i32>,
    /// Recovery analysis exhausted a checked work budget. Containment is
    /// degraded fail-closed: the topological order is empty and no
    /// frontier is eligible until the persisted cycle is repaired.
    graph_analysis_truncated: bool,
}
impl ValidatedReadingInputs {
    /// Strict authoring validation: any cycle rejects the complete write.
    pub fn new(
        inputs: OptionInputs,
        names: &BTreeMap<i32, String>,
    ) -> Result<Self, ValidationError> {
        Self::new_for_order(inputs, names, None)
    }

    // Only a reader-requested reorder is an explicit series constraint;
    // persisted positions in ordinary snapshots remain inferred fallback.
    pub(crate) fn new_for_order(
        inputs: OptionInputs,
        names: &BTreeMap<i32, String>,
        requested_order: Option<i32>,
    ) -> Result<Self, ValidationError> {
        if inputs_exceed_graph_budget(&inputs) {
            return Err(invalid(GRAPH_BUDGET_EXCEEDED_MESSAGE));
        }
        inputs.require_resolved().map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            invalid("Unresolved reading reference")
        })?;
        let snapshot = Snapshot::from_inputs(&inputs, names);
        let edges = constraint_edges_for_order(&snapshot, requested_order)?;
        let topological_order = validate_with_edges(&snapshot, &edges)?;
        Ok(Self {
            inputs,
            topological_order,
            edges,
            graph_problem: None,
            cyclic_issue_ids: BTreeSet::new(),
            affected_thread_ids: BTreeSet::new(),
            graph_analysis_truncated: false,
        })
    }

    /// Read-path containment: isolate cyclic components instead of failing a whole request.
    ///
    /// The returned structure reports the exact cycle and excludes only the
    /// cyclic Issues from eligibility. Writes must still use [`Self::new`].
    pub fn contained(
        inputs: OptionInputs,
        names: &BTreeMap<i32, String>,
    ) -> Result<Self, ValidationError> {
        Self::contained_for_order(inputs, names, None)
    }

    // Only a reader-requested reorder is an explicit series constraint;
    // persisted positions in ordinary snapshots remain inferred fallback.
    pub(crate) fn contained_for_order(
        inputs: OptionInputs,
        names: &BTreeMap<i32, String>,
        requested_order: Option<i32>,
    ) -> Result<Self, ValidationError> {
        if inputs_exceed_graph_budget(&inputs) {
            let problem = GraphProblem {
                analysis_truncated: true,
                ..Default::default()
            };
            return Ok(Self {
                inputs,
                topological_order: Vec::new(),
                edges: BTreeSet::new(),
                graph_problem: Some(problem),
                cyclic_issue_ids: BTreeSet::new(),
                affected_thread_ids: BTreeSet::new(),
                graph_analysis_truncated: true,
            });
        }
        inputs.require_resolved().map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            invalid("Unresolved reading reference")
        })?;
        let snapshot = Snapshot::from_inputs(&inputs, names);
        // Upstream stop first: edge materialization runs under the checked
        // graph budget. Over-budget degrades fail-closed here — no canonical
        // adjacency/residual scan and no recovery traversal run at all —
        // while strict `new` above rejects the same condition as a contract
        // error via `constraint_edges`.
        let mut graph_budget = recovery_bounds::GraphMaterializationBudget::default();
        let edges = match constraint_edges_bounded(&snapshot, requested_order, &mut graph_budget) {
            Ok(edges) => edges,
            Err(EdgeBuildError::Budget(budget)) => {
                let problem = GraphProblem {
                    analysis_truncated: true,
                    analysis_nodes_visited: budget.nodes_examined,
                    analysis_edges_followed: budget.edges_examined,
                    ..Default::default()
                };
                return Ok(Self {
                    inputs,
                    topological_order: Vec::new(),
                    edges: BTreeSet::new(),
                    graph_problem: Some(problem),
                    cyclic_issue_ids: BTreeSet::new(),
                    affected_thread_ids: BTreeSet::new(),
                    graph_analysis_truncated: true,
                });
            }
            Err(EdgeBuildError::Invalid(error)) => return Err(error),
        };
        // Acyclic data must be byte-for-byte identical to the strict result.
        // Only run cycle analysis after the canonical validator reports one.
        // The canonical validator is now budget-bounded upstream (checked
        // length pre-checks before allocation, charged examinations), and
        // the recovery-specific work after it (cycle analysis and the
        // containment topological order) is budget-bounded below and
        // degrades fail-closed instead of rescanning the full snapshot
        // when a budget is exhausted.
        match validate_with_edges(&snapshot, &edges) {
            Ok(topological_order) => Ok(Self {
                inputs,
                topological_order,
                edges,
                graph_problem: None,
                cyclic_issue_ids: BTreeSet::new(),
                affected_thread_ids: BTreeSet::new(),
                graph_analysis_truncated: false,
            }),
            Err(ValidationError::Cycle { .. }) => {
                let (mut problem, cyclic, affected_thread_ids) =
                    recovery_bounds::analyze_cycles(&snapshot, &edges);
                let analysis_truncated = problem.analysis_truncated;
                let (topological_order, graph_analysis_truncated) = if analysis_truncated {
                    // Degraded fail-closed: no full-snapshot topological
                    // recomputation runs on this path.
                    (Vec::new(), true)
                } else {
                    let mut budget = recovery_bounds::AnalysisBudget::default();
                    match topological_order(&snapshot, &edges, &cyclic, &mut budget) {
                        Some(order) => (order, false),
                        None if budget.truncated => {
                            problem.analysis_truncated = true;
                            problem.analysis_nodes_visited = problem
                                .analysis_nodes_visited
                                .saturating_add(budget.nodes_visited);
                            problem.analysis_edges_followed = problem
                                .analysis_edges_followed
                                .saturating_add(budget.edges_followed);
                            (Vec::new(), true)
                        }
                        None => return Err(invalid("Reading graph containment failed")),
                    }
                };
                let graph_problem =
                    (graph_analysis_truncated || !cyclic.is_empty()).then_some(problem);
                Ok(Self {
                    inputs,
                    topological_order,
                    edges,
                    graph_problem,
                    cyclic_issue_ids: cyclic,
                    affected_thread_ids,
                    graph_analysis_truncated,
                })
            }
            Err(other) => Err(other),
        }
    }
    pub fn inputs(&self) -> &OptionInputs {
        &self.inputs
    }
    pub fn topological_order(&self) -> &[i32] {
        &self.topological_order
    }
    pub fn graph_problem(&self) -> Option<&GraphProblem> {
        self.graph_problem.as_ref()
    }
    /// Full cyclic exclusion set for eligibility containment, before the
    /// reported-collection caps applied to `GraphProblem`.
    pub(crate) fn cyclic_issue_ids(&self) -> &BTreeSet<i32> {
        &self.cyclic_issue_ids
    }
    /// Full affected-thread set for eligibility isolation, before the
    /// reported-collection caps applied to `GraphProblem`.
    pub(crate) fn affected_thread_ids(&self) -> &BTreeSet<i32> {
        &self.affected_thread_ids
    }

    /// One frontier selector for graph blockers, the evaluator, and Roll/audit
    /// projection. An authored member takes precedence over unrelated natural
    /// fallback. A real same-Thread prerequisite remains actionable first.
    pub(crate) fn next_unread_by_thread(&self) -> BTreeMap<i32, i32> {
        if self.graph_analysis_truncated {
            return BTreeMap::new();
        }
        let by_id: HashMap<_, _> = self
            .inputs
            .core
            .issues
            .iter()
            .map(|issue| (issue.id, issue))
            .collect();
        let unread = |id: i32| {
            by_id.get(&id).is_some_and(|issue| issue.status == "unread")
                && !self.inputs.excluded_issue_ids.contains(&id)
                && !self.cyclic_issue_ids.contains(&id)
        };
        let mut fallback: BTreeMap<i32, (i32, i32)> = BTreeMap::new();
        for issue in &self.inputs.core.issues {
            if unread(issue.id) {
                let key = (issue.position, issue.id);
                let first = fallback.entry(issue.thread_id).or_insert(key);
                *first = (*first).min(key);
            }
        }
        let strict_members: HashSet<i32> = self
            .inputs
            .lists
            .iter()
            .filter(|list| list.mode == "strict")
            .flat_map(|list| list.entries.iter())
            .filter(|entry| !entry.skipped)
            .map(|entry| entry.issue_id)
            .collect();
        let mut next: BTreeMap<i32, i32> = fallback
            .into_iter()
            .map(|(thread, (_, id))| (thread, id))
            .collect();
        if strict_members.is_empty() {
            return next;
        }

        let mut incoming: HashMap<i32, Vec<i32>> = HashMap::new();
        for edge in &self.edges {
            let source = edge.source_issue_id;
            let target = edge.target_issue_id;
            if by_id
                .get(&source)
                .zip(by_id.get(&target))
                .is_some_and(|(left, right)| left.thread_id == right.thread_id)
            {
                incoming.entry(target).or_default().push(source);
            }
        }
        // The stable graph is already topologically ordered. Propagate the
        // first unread same-Thread ancestor once per edge (including across
        // read intermediates); do not repeatedly traverse a Thread per target.
        let mut first_ancestor: HashMap<i32, (usize, i32)> = HashMap::new();
        let mut anchored = HashSet::new();
        for (rank, &id) in self.topological_order().iter().enumerate() {
            let mut first = unread(id).then_some((rank, id));
            if let Some(sources) = incoming.get(&id) {
                for source in sources {
                    if let Some(&candidate) = first_ancestor.get(source) {
                        first = Some(first.map_or(candidate, |current| current.min(candidate)));
                    }
                }
            }
            if let Some(candidate) = first {
                first_ancestor.insert(id, candidate);
                if unread(id) && strict_members.contains(&id) {
                    let thread = by_id[&id].thread_id;
                    if anchored.insert(thread) {
                        next.insert(thread, candidate.1);
                    }
                }
            }
        }
        // A completed strict list can still leave unlisted comics with an
        // explicit prerequisite opposite to the inferred series order.
        // Honor that prerequisite even without an unread authored anchor.
        for (thread, id) in &mut next {
            if anchored.contains(thread) {
                continue;
            }
            if let Some(&(_, ancestor)) = first_ancestor.get(id) {
                *id = ancestor;
            }
        }
        next
    }

    /// Return all currently unsatisfied incoming edges, including for a
    /// pending thread held behind prerequisites. Preserve original provenance.
    /// Edges touching a cyclic component are excluded so one corrupt subgraph
    /// cannot block healthy Threads.
    pub fn unsatisfied_edges(&self) -> Result<Vec<ConstraintEdge>, ValidationError> {
        if self.graph_analysis_truncated {
            // Degraded containment: no eligibility is derived from a
            // partial analysis, and no full-graph scan runs to fake one.
            return Ok(Vec::new());
        }
        let incomplete: HashSet<i32> = self
            .inputs
            .core
            .issues
            .iter()
            .filter(|issue| {
                issue.status != "read" && !self.inputs.excluded_issue_ids.contains(&issue.id)
            })
            .map(|issue| issue.id)
            .collect();

        let mut unsatisfied: BTreeSet<ConstraintEdge> = self
            .edges
            .iter()
            .filter(|edge| {
                // A cyclic source stays unread until repair, so its explicit
                // prerequisite/ordering edge must keep blocking a healthy
                // target. Only edges wholly inside the cyclic component are
                // neutralized.
                !self.cyclic_issue_ids.contains(&edge.target_issue_id)
                    && incomplete.contains(&edge.source_issue_id)
            })
            .cloned()
            .collect();

        // The graph used for cycle validation has adjacent strict-list edges.
        // Those edges alone cannot enforce live strict order after an out-of-order
        // read: A (unread) -> B (read) -> C (unread) makes C appear eligible.
        // Add runtime-only blockers from every earlier unread list entry to the
        // current Thread frontiers. Do not add these edges to the stable graph:
        // cycle validation must remain independent of mutable reading status.
        //
        // This matches Python reading_list_evaluator._list_blockers, including
        // list skips, collection exclusions, approved volume overlaps, and holds.
        let frontiers: HashSet<i32> = self.next_unread_by_thread().into_values().collect();
        let volumes: HashMap<i32, &str> = self
            .inputs
            .core
            .issues
            .iter()
            .filter_map(|issue| {
                self.inputs
                    .thread_volumes
                    .get(&issue.thread_id)
                    .map(|volume| (issue.id, volume.as_str()))
            })
            .collect();

        for list in &self.inputs.lists {
            let list_name = label(&list.name, list.list_id);
            let strict_origin = format!("list {list_name} strict order");
            let hold_origin = format!("list {list_name} hold");
            let mut waiting_by_volume: HashMap<&str, HashSet<&str>> = HashMap::new();
            for decision in &list.overlap_decisions {
                waiting_by_volume
                    .entry(decision.continuing_volume_id.as_str())
                    .or_default()
                    .insert(decision.waiting_volume_id.as_str());
            }

            let mut earlier_unread: Vec<i32> = Vec::new();
            let mut hold_unread: Vec<i32> = Vec::new();
            for entry in list.entries.iter().filter(|entry| {
                !entry.skipped && !self.inputs.excluded_issue_ids.contains(&entry.issue_id)
            }) {
                if incomplete.contains(&entry.issue_id) {
                    if frontiers.contains(&entry.issue_id)
                        && !self.cyclic_issue_ids.contains(&entry.issue_id)
                    {
                        if list.mode == "strict" {
                            let waiting = volumes
                                .get(&entry.issue_id)
                                .and_then(|volume| waiting_by_volume.get(volume));
                            for source in &earlier_unread {
                                let exempt = waiting.is_some_and(|waiting_volumes| {
                                    volumes
                                        .get(source)
                                        .is_some_and(|volume| waiting_volumes.contains(volume))
                                });
                                if !exempt {
                                    unsatisfied.insert(ConstraintEdge::in_list(
                                        *source,
                                        entry.issue_id,
                                        &strict_origin,
                                        list.list_id,
                                    ));
                                }
                            }
                        }
                        for source in &hold_unread {
                            unsatisfied.insert(ConstraintEdge::in_list(
                                *source,
                                entry.issue_id,
                                &hold_origin,
                                list.list_id,
                            ));
                        }
                        if entry.gate == "hold" {
                            for source in &earlier_unread {
                                unsatisfied.insert(ConstraintEdge::in_list(
                                    *source,
                                    entry.issue_id,
                                    &hold_origin,
                                    list.list_id,
                                ));
                            }
                        }
                    }
                    earlier_unread.push(entry.issue_id);
                }
                if entry.gate == "hold" {
                    // A previously read hold cannot release later entries while
                    // an issue preceding that hold is still unread.
                    hold_unread.clone_from(&earlier_unread);
                }
            }
        }

        Ok(unsatisfied.into_iter().collect())
    }

    /// Live Reading List frontiers. Ignore stale stored blocked/frontier fields:
    /// the validated dependency graph and issue statuses are authoritative.
    /// Exactly one next unread issue per active queue thread can be eligible.
    /// Reader-owned Roll tag filters are applied here as part of the single
    /// canonical eligibility evaluator (no second evaluator / no flag).
    pub fn eligible_frontiers(&self) -> Result<Vec<EligibleFrontier>, ValidationError> {
        let mut frontiers = self.eligible_frontiers_unfiltered_by_tags()?;
        if let Some(filter) = self.inputs.roll_tag_filter.as_ref() {
            if crate::roll_tag_filter_query::is_active(filter) {
                let empty = std::collections::BTreeSet::new();
                frontiers.retain(|frontier| {
                    let tags = self
                        .inputs
                        .roll_filter_issue_tag_hits
                        .get(&frontier.issue_id)
                        .unwrap_or(&empty);
                    crate::roll_tag_filter_query::matches(filter, tags)
                });
            }
        }
        Ok(frontiers)
    }

    /// Constraint-eligible frontiers before reader-owned Roll tag filters.
    fn eligible_frontiers_unfiltered_by_tags(
        &self,
    ) -> Result<Vec<EligibleFrontier>, ValidationError> {
        // Scan for first eligible unread per thread (by position) so unordered-only
        // issues appear as frontiers even when first-by-position is strict-blocked.
        let edges = self.unsatisfied_edges()?;
        let mut e: HashMap<i32, Vec<ConstraintEdge>> = HashMap::new();
        for x in edges {
            e.entry(x.target_issue_id).or_default().push(x);
        }
        let a = self.inputs.as_of_date;
        let osb: HashMap<i32, Option<String>> = self
            .inputs
            .core
            .issues
            .iter()
            .map(|i| (i.id, i.on_sale_date.clone()))
            .collect();
        let ubt: HashMap<i32, Vec<i32>> = self
            .inputs
            .core
            .issues
            .iter()
            .filter(|i| {
                i.status == "unread"
                    && !self.inputs.excluded_issue_ids.contains(&i.id)
                    && !self.cyclic_issue_ids.contains(&i.id)
            })
            .fold(HashMap::new(), |mut m, i| {
                m.entry(i.thread_id).or_default().push(i.id);
                m
            });
        let ac: HashSet<i32> = self
            .inputs
            .core
            .threads
            .iter()
            .filter(|t| t.status == "active")
            .map(|t| t.id)
            .collect();
        let mut f = Vec::new();
        for s in &self.inputs.core.stored {
            if !ac.contains(&s.thread_id)
                || s.queue_position < 1
                || self.affected_thread_ids.contains(&s.thread_id)
            {
                continue;
            }
            if let Some(v) = ubt.get(&s.thread_id) {
                for &i in v {
                    let unsat = e.get(&i).cloned().unwrap_or_default();
                    let on_sale = osb.get(&i).and_then(|d| d.as_deref());
                    let rd = is_future_release(on_sale, a)
                        .then(|| on_sale.unwrap_or_default().to_string())
                        .filter(|d| !d.is_empty());
                    if unsat.is_empty() && rd.is_none() {
                        f.push(EligibleFrontier {
                            thread_id: s.thread_id,
                            issue_id: i,
                            queue_position: s.queue_position,
                        });
                        break;
                    }
                }
            }
        }
        f.sort_by_key(|x| (x.queue_position, x.thread_id));
        Ok(f)
    }

    /// Every active queued Thread's live frontier with the unsatisfied Reading List
    /// edges that target it. The frontier set, the edge set and the candidate
    /// filters come from this evaluator — the one Reading List authority — so the
    /// read-only frontier audit (#4198) sees exactly what Roll, Queue and the
    /// reading-boundary resources see, including which frontiers stay blocked.
    pub fn frontier_blockers(&self) -> Result<Vec<FrontierBlockers>, ValidationError> {
        if self.graph_analysis_truncated {
            return Ok(Vec::new());
        }
        let edges = self.unsatisfied_edges()?;
        // Group blockers by target once (bounded by the unsatisfied set
        // itself) instead of rescanning every edge for every frontier.
        let mut edges_by_target: HashMap<i32, Vec<ConstraintEdge>> = HashMap::with_capacity(
            recovery_bounds::bounded_capacity(edges.len(), MAX_GRAPH_EDGES),
        );
        for edge in edges {
            edges_by_target
                .entry(edge.target_issue_id)
                .or_default()
                .push(edge);
        }
        let as_of_date = self.inputs.as_of_date;
        let on_sale_by_issue: HashMap<i32, Option<String>> = self
            .inputs
            .core
            .issues
            .iter()
            .map(|issue| (issue.id, issue.on_sale_date.clone()))
            .collect();
        let next_unread = self.next_unread_by_thread();
        let active: HashSet<i32> = self
            .inputs
            .core
            .threads
            .iter()
            .filter(|thread| thread.status == "active")
            .map(|thread| thread.id)
            .collect();

        let mut frontiers: Vec<FrontierBlockers> = self
            .inputs
            .core
            .stored
            .iter()
            .filter(|stored| active.contains(&stored.thread_id) && stored.queue_position >= 1)
            .filter(|stored| !self.affected_thread_ids.contains(&stored.thread_id))
            .filter_map(|stored| {
                let issue_id = next_unread.get(&stored.thread_id)?;
                let unsatisfied = edges_by_target.get(issue_id).cloned().unwrap_or_default();
                let on_sale = on_sale_by_issue
                    .get(issue_id)
                    .and_then(|date| date.as_deref());
                let release_date = is_future_release(on_sale, as_of_date)
                    .then(|| on_sale.unwrap_or_default().to_string())
                    .filter(|date| !date.is_empty());
                Some(FrontierBlockers {
                    thread_id: stored.thread_id,
                    issue_id: *issue_id,
                    queue_position: stored.queue_position,
                    unsatisfied,
                    release_date,
                })
            })
            .collect();
        frontiers.sort_by_key(|frontier| (frontier.queue_position, frontier.thread_id));
        Ok(frontiers)
    }
}

#[cfg(test)]
mod bounded_validation_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        option_inputs::{
            Prerequisite as OptionPrerequisite, ReadingEntry, ReadingList, UnresolvedReference,
        },
        reading_inputs::{CoreReadingInputs, ReadingIssue, ReadingThread, StoredThreadEligibility},
    };
    fn inputs() -> OptionInputs {
        OptionInputs {
            core: CoreReadingInputs {
                threads: vec![ReadingThread {
                    id: 8,
                    status: "completed".into(),
                    title: "Series".into(),
                }],
                issues: vec![
                    ReadingIssue {
                        id: 12,
                        thread_id: 8,
                        position: 1,
                        status: "read".into(),
                        issue_number: "1".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 13,
                        thread_id: 8,
                        position: 2,
                        status: "unread".into(),
                        issue_number: "2".into(),
                        on_sale_date: None,
                    },
                ],
                stored: vec![],
            },
            thread_volumes: BTreeMap::new(),
            lists: vec![],
            prerequisites: vec![],
            excluded_issue_ids: BTreeSet::from([12]),
            unresolved: vec![],
            roll_tag_filter: None,
            roll_filter_issue_tag_hits: std::collections::BTreeMap::new(),
            as_of_date: None,
        }
    }
    #[test]
    fn reading_frontier_uses_live_graph_and_next_unread_not_stale_stored_flags() {
        use crate::reading_inputs::StoredThreadEligibility;
        fn fixture(strict: bool, skipped: bool, exclude_other: bool) -> OptionInputs {
            let mut source = inputs();
            source.core.threads[0].status = "active".into();
            source.core.threads.push(ReadingThread {
                id: 9,
                status: "active".into(),
                title: "Other series".into(),
            });
            source.core.issues.push(ReadingIssue {
                id: 22,
                thread_id: 9,
                position: 1,
                status: "unread".into(),
                issue_number: "1".into(),
                on_sale_date: None,
            });
            source.core.stored.extend([
                StoredThreadEligibility {
                    thread_id: 8,
                    next_issue_id: None,
                    is_blocked: true,
                    queue_position: 2,
                },
                StoredThreadEligibility {
                    thread_id: 9,
                    next_issue_id: Some(22),
                    is_blocked: false,
                    queue_position: 1,
                },
            ]);
            if strict {
                source.lists.push(ReadingList {
                    list_id: 44,
                    mode: "strict".into(),
                    name: "Curated".into(),
                    entries: vec![
                        ReadingEntry {
                            issue_id: 13,
                            gate: "none".into(),
                            skipped,
                        },
                        ReadingEntry {
                            issue_id: 22,
                            gate: "none".into(),
                            skipped: false,
                        },
                    ],
                    overlap_decisions: vec![],
                });
            }
            if exclude_other {
                source.excluded_issue_ids.insert(22);
            }
            source
        }
        let frontiers = |source: OptionInputs| {
            ValidatedReadingInputs::new(source, &BTreeMap::new())
                .unwrap()
                .eligible_frontiers()
                .unwrap()
                .into_iter()
                .map(|candidate| candidate.issue_id)
                .collect::<Vec<_>>()
        };
        // Stale stored blockers/frontier pointers cannot decide eligibility.
        assert_eq!(frontiers(fixture(false, false, false)), vec![22, 13]);
        assert_eq!(frontiers(fixture(true, false, false)), vec![13]);
        // Skipped list entries do not create predecessor gates.
        assert_eq!(frontiers(fixture(true, true, false)), vec![22, 13]);
        // Collection exclusions never return excluded issues.
        assert_eq!(frontiers(fixture(false, false, true)), vec![13]);
    }

    #[test]
    fn execution_capability_checks_cycles_read_and_excluded_nodes_and_unresolved_references() {
        let valid = ValidatedReadingInputs::new(inputs(), &BTreeMap::new())
            .ok()
            .unwrap();
        assert_eq!(valid.topological_order(), &[12, 13]);
        assert_eq!(valid.inputs().core.issues.len(), 2);
        let mut cyclic = inputs();
        cyclic.lists.push(ReadingList {
            list_id: 9,
            mode: "strict".into(),
            name: "Curated".into(),
            entries: vec![
                ReadingEntry {
                    issue_id: 13,
                    gate: "none".into(),
                    skipped: false,
                },
                ReadingEntry {
                    issue_id: 12,
                    gate: "none".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![],
        });
        cyclic.prerequisites.push(OptionPrerequisite {
            prerequisite_id: 79,
            source_issue_id: 12,
            target_issue_id: 13,
            origin: "reader".into(),
            provenance: vec![],
        });
        let error = ValidatedReadingInputs::new(cyclic, &BTreeMap::from([(9, "Curated".into())]))
            .err()
            .unwrap();
        let ValidationError::Cycle { message, edges } = error else {
            panic!("expected cycle")
        };
        assert!(message.contains("list Curated strict order"));
        assert_eq!(edges.len(), 2);
        let mut unresolved = inputs();
        unresolved.unresolved.push(UnresolvedReference {
            kind: "list_entry",
            object_id: 99,
        });
        assert!(matches!(
            ValidatedReadingInputs::new(unresolved, &BTreeMap::new()),
            Err(ValidationError::InvalidSnapshot { .. })
        ));
    }

    #[test]
    fn converted_prerequisites_do_not_enter_canonical_validation() {
        let snapshot = Snapshot {
            threads: vec![Thread {
                thread_id: 1,
                name: "X-Force".into(),
                comicvine_volume_id: None,
            }],
            issues: vec![
                Issue {
                    issue_id: 10,
                    thread_id: 1,
                    position: 1,
                    status: "unread".into(),
                },
                Issue {
                    issue_id: 11,
                    thread_id: 1,
                    position: 2,
                    status: "unread".into(),
                },
            ],
            lists: vec![],
            prerequisites: vec![Prerequisite {
                prerequisite_id: 77,
                source_issue_id: 11,
                target_issue_id: 10,
                origin: "converted".into(),
                provenance: vec!["historical classification unknown".into()],
            }],
            excluded_issue_ids: BTreeSet::new(),
        };
        assert_eq!(validate(&snapshot).unwrap(), vec![10, 11]);

        let mut reader_authored = snapshot;
        reader_authored.prerequisites[0].origin = "reader".into();
        reader_authored.prerequisites[0].provenance.clear();
        let ValidationError::Cycle { message, edges } = validate(&reader_authored).unwrap_err()
        else {
            panic!("expected a reader-authored cycle")
        };
        assert!(message.contains("Issue 10 --[Thread X-Force series order]--> Issue 11"));
        assert!(message.contains("prerequisite 77 (reader)"), "{message}");
        assert_eq!(edges.len(), 2);

        // The same invariant holds through the canonical DB-loaded input path.
        let mut source = inputs();
        source.prerequisites.push(OptionPrerequisite {
            prerequisite_id: 78,
            source_issue_id: 13,
            target_issue_id: 12,
            origin: "converted".into(),
            provenance: vec!["historical classification unknown".into()],
        });
        assert!(ValidatedReadingInputs::new(source.clone(), &BTreeMap::new()).is_ok());
        source.prerequisites[0].origin = "reader".into();
        assert!(matches!(
            ValidatedReadingInputs::new(source, &BTreeMap::new()),
            Err(ValidationError::Cycle { .. })
        ));
    }

    #[test]
    fn unknown_historical_prerequisites_stay_enforced_without_fabricated_reader_origin() {
        let snapshot = Snapshot {
            threads: vec![Thread {
                thread_id: 1,
                name: "X-Force".into(),
                comicvine_volume_id: None,
            }],
            issues: vec![
                Issue {
                    issue_id: 10,
                    thread_id: 1,
                    position: 1,
                    status: "unread".into(),
                },
                Issue {
                    issue_id: 11,
                    thread_id: 1,
                    position: 2,
                    status: "unread".into(),
                },
            ],
            lists: vec![],
            prerequisites: vec![Prerequisite {
                prerequisite_id: 77,
                source_issue_id: 11,
                target_issue_id: 10,
                origin: "unknown".into(),
                provenance: vec!["historical classification unknown".into()],
            }],
            excluded_issue_ids: BTreeSet::new(),
        };
        let ValidationError::Cycle { message, edges } = validate(&snapshot).unwrap_err() else {
            panic!("expected an unknown-historical cycle")
        };
        assert!(message.contains("prerequisite 77 (unknown"), "{message}");
        assert!(!message.contains("(reader)"), "{message}");
        assert_eq!(edges.len(), 2);

        let mut source = inputs();
        source.prerequisites.push(OptionPrerequisite {
            prerequisite_id: 78,
            source_issue_id: 13,
            target_issue_id: 12,
            origin: "unknown".into(),
            provenance: vec!["historical classification unknown".into()],
        });
        assert!(matches!(
            ValidatedReadingInputs::new(source, &BTreeMap::new()),
            Err(ValidationError::Cycle { .. })
        ));
    }

    fn pool_inputs(
        thread_status: &str,
        queue_position: i32,
        issue_status: &str,
        excluded: bool,
    ) -> OptionInputs {
        let mut source = OptionInputs {
            core: CoreReadingInputs {
                threads: vec![ReadingThread {
                    id: 8,
                    status: thread_status.into(),
                    title: "Series".into(),
                }],
                issues: vec![ReadingIssue {
                    id: 13,
                    thread_id: 8,
                    position: 1,
                    status: issue_status.into(),
                    issue_number: "1".into(),
                    on_sale_date: None,
                }],
                stored: vec![StoredThreadEligibility {
                    thread_id: 8,
                    next_issue_id: None,
                    is_blocked: false,
                    queue_position,
                }],
            },
            thread_volumes: BTreeMap::new(),
            lists: vec![],
            prerequisites: vec![],
            excluded_issue_ids: BTreeSet::new(),
            unresolved: vec![],
            roll_tag_filter: None,
            roll_filter_issue_tag_hits: std::collections::BTreeMap::new(),
            as_of_date: None,
        };
        if excluded {
            source.excluded_issue_ids.insert(13);
        }
        source
    }

    fn reason(source: OptionInputs) -> PoolReason {
        let validated = ValidatedReadingInputs::new(source, &BTreeMap::new()).unwrap();
        let candidates = validated.eligible_frontiers().unwrap();
        pool_reason(validated.inputs(), &candidates)
    }

    #[test]
    fn empty_pool_reason_distinguishes_completed_out_of_pool_and_no_series() {
        assert_eq!(
            reason(pool_inputs("active", 1, "read", false)),
            PoolReason::AllCompleted
        );
        assert_eq!(
            reason(pool_inputs("active", 1, "unread", true)),
            PoolReason::AllOutOfPool
        );
        assert_eq!(
            reason(pool_inputs("active", 0, "unread", false)),
            PoolReason::AllOutOfPool
        );
        assert_eq!(
            reason(pool_inputs("completed", 1, "unread", false)),
            PoolReason::AllOutOfPool
        );
        let mut empty = pool_inputs("active", 1, "unread", false);
        empty.core.threads.clear();
        empty.core.issues.clear();
        empty.core.stored.clear();
        assert_eq!(reason(empty), PoolReason::NoSeries);
    }

    #[test]
    fn empty_pool_reason_reports_all_blocked_and_ready_frontiers() {
        assert_eq!(
            reason(pool_inputs("active", 1, "unread", false)),
            PoolReason::Ready
        );

        // An owner-scoped prerequisite from an unqueued series blocks the only
        // in-play frontier, so the pool is empty for a real reading-order reason.
        let mut blocked = pool_inputs("active", 1, "unread", false);
        blocked.core.threads.push(ReadingThread {
            id: 9,
            status: "active".into(),
            title: "Prequel series".into(),
        });
        blocked.core.issues.push(ReadingIssue {
            id: 22,
            thread_id: 9,
            position: 1,
            status: "unread".into(),
            issue_number: "1".into(),
            on_sale_date: None,
        });
        blocked.core.stored.push(StoredThreadEligibility {
            thread_id: 9,
            next_issue_id: None,
            is_blocked: false,
            queue_position: 0,
        });
        blocked.prerequisites.push(OptionPrerequisite {
            prerequisite_id: 77,
            source_issue_id: 22,
            target_issue_id: 13,
            origin: "reader".into(),
            provenance: vec![],
        });
        assert_eq!(reason(blocked), PoolReason::AllBlocked);
    }

    fn graph_inputs() -> OptionInputs {
        OptionInputs {
            core: CoreReadingInputs {
                threads: vec![
                    ReadingThread {
                        id: 8,
                        status: "active".into(),
                        title: "B.P.R.D.: Hell on Earth — Wasteland".into(),
                    },
                    ReadingThread {
                        id: 9,
                        status: "active".into(),
                        title: "Healthy series".into(),
                    },
                ],
                issues: vec![
                    ReadingIssue {
                        id: 11,
                        thread_id: 8,
                        position: 1,
                        status: "unread".into(),
                        issue_number: "130".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 12,
                        thread_id: 8,
                        position: 2,
                        status: "unread".into(),
                        issue_number: "139".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 13,
                        thread_id: 8,
                        position: 3,
                        status: "unread".into(),
                        issue_number: "140".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 14,
                        thread_id: 8,
                        position: 4,
                        status: "unread".into(),
                        issue_number: "142".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 21,
                        thread_id: 9,
                        position: 1,
                        status: "unread".into(),
                        issue_number: "1".into(),
                        on_sale_date: None,
                    },
                ],
                stored: vec![
                    StoredThreadEligibility {
                        thread_id: 8,
                        next_issue_id: None,
                        is_blocked: false,
                        queue_position: 1,
                    },
                    StoredThreadEligibility {
                        thread_id: 9,
                        next_issue_id: None,
                        is_blocked: false,
                        queue_position: 2,
                    },
                ],
            },
            thread_volumes: BTreeMap::new(),
            lists: vec![ReadingList {
                list_id: 7,
                mode: "strict".into(),
                name: "Julix Comics (Unread)".into(),
                entries: vec![
                    ReadingEntry {
                        issue_id: 14,
                        gate: "none".into(),
                        skipped: false,
                    },
                    ReadingEntry {
                        issue_id: 11,
                        gate: "none".into(),
                        skipped: false,
                    },
                ],
                overlap_decisions: vec![],
            }],
            prerequisites: [(11, 12), (12, 13), (13, 14)]
                .into_iter()
                .enumerate()
                .map(
                    |(index, (source_issue_id, target_issue_id))| OptionPrerequisite {
                        prerequisite_id: 200 + index as i32,
                        source_issue_id,
                        target_issue_id,
                        origin: "reader".into(),
                        provenance: vec![],
                    },
                )
                .collect(),
            excluded_issue_ids: BTreeSet::new(),
            unresolved: vec![],
            roll_tag_filter: None,
            roll_filter_issue_tag_hits: std::collections::BTreeMap::new(),
            as_of_date: None,
        }
    }

    fn muse_inputs() -> OptionInputs {
        OptionInputs {
            core: CoreReadingInputs {
                threads: vec![
                    ReadingThread {
                        id: 1,
                        status: "active".into(),
                        title: "Superman".into(),
                    },
                    ReadingThread {
                        id: 2,
                        status: "active".into(),
                        title: "Batman".into(),
                    },
                    ReadingThread {
                        id: 3,
                        status: "active".into(),
                        title: "Unaffected".into(),
                    },
                ],
                issues: vec![
                    ReadingIssue {
                        id: 101,
                        thread_id: 1,
                        position: 1,
                        status: "unread".into(),
                        issue_number: "1".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 102,
                        thread_id: 1,
                        position: 2,
                        status: "unread".into(),
                        issue_number: "2".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 201,
                        thread_id: 2,
                        position: 1,
                        status: "unread".into(),
                        issue_number: "1".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 202,
                        thread_id: 2,
                        position: 2,
                        status: "unread".into(),
                        issue_number: "2".into(),
                        on_sale_date: None,
                    },
                    ReadingIssue {
                        id: 301,
                        thread_id: 3,
                        position: 1,
                        status: "unread".into(),
                        issue_number: "1".into(),
                        on_sale_date: None,
                    },
                ],
                stored: vec![
                    StoredThreadEligibility {
                        thread_id: 1,
                        next_issue_id: None,
                        is_blocked: false,
                        queue_position: 1,
                    },
                    StoredThreadEligibility {
                        thread_id: 2,
                        next_issue_id: None,
                        is_blocked: false,
                        queue_position: 2,
                    },
                    StoredThreadEligibility {
                        thread_id: 3,
                        next_issue_id: None,
                        is_blocked: false,
                        queue_position: 3,
                    },
                ],
            },
            thread_volumes: BTreeMap::new(),
            lists: vec![
                ReadingList {
                    list_id: 1,
                    mode: "strict".into(),
                    name: "List One".into(),
                    entries: vec![
                        ReadingEntry {
                            issue_id: 102,
                            gate: "none".into(),
                            skipped: false,
                        },
                        ReadingEntry {
                            issue_id: 201,
                            gate: "none".into(),
                            skipped: false,
                        },
                    ],
                    overlap_decisions: vec![],
                },
                ReadingList {
                    list_id: 2,
                    mode: "strict".into(),
                    name: "List Two".into(),
                    entries: vec![
                        ReadingEntry {
                            issue_id: 202,
                            gate: "none".into(),
                            skipped: false,
                        },
                        ReadingEntry {
                            issue_id: 101,
                            gate: "none".into(),
                            skipped: false,
                        },
                    ],
                    overlap_decisions: vec![],
                },
            ],
            prerequisites: [(101, 102), (201, 202)]
                .into_iter()
                .enumerate()
                .map(
                    |(index, (source_issue_id, target_issue_id))| OptionPrerequisite {
                        prerequisite_id: 200 + index as i32,
                        source_issue_id,
                        target_issue_id,
                        origin: "reader".into(),
                        provenance: vec![],
                    },
                )
                .collect(),
            excluded_issue_ids: BTreeSet::new(),
            unresolved: vec![],
            roll_tag_filter: None,
            roll_filter_issue_tag_hits: std::collections::BTreeMap::new(),
            as_of_date: None,
        }
    }

    #[test]
    fn bp_rd_cycle_is_isolated_and_strict_authoring_still_rejects_it() {
        let names = BTreeMap::from([(7, "Julix Comics (Unread)".to_string())]);
        let error = ValidatedReadingInputs::new(graph_inputs(), &names)
            .err()
            .expect("authoring must reject the cycle");
        let ValidationError::Cycle { message, edges } = error else {
            panic!("expected a cycle")
        };
        assert!(message.contains("list Julix Comics (Unread) strict order"));
        assert_eq!(edges.len(), 4);

        let contained = ValidatedReadingInputs::contained(graph_inputs(), &names).unwrap();
        let problem = contained.graph_problem().expect("cycle is reported");
        assert_eq!(problem.cyclic_issue_ids, BTreeSet::from([11, 12, 13, 14]));
        assert_eq!(problem.affected_thread_ids, BTreeSet::from([8]));
        assert_eq!(problem.affected_list_ids, BTreeSet::from([7]));
        assert!(problem
            .summary()
            .contains("Issue 14 --[list Julix Comics (Unread) strict order]--> Issue 11"));
        // The unrelated Thread remains rollable; only the cyclic component is withheld.
        let frontiers = contained.eligible_frontiers().unwrap();
        assert_eq!(frontiers.len(), 1);
        assert_eq!(frontiers[0].thread_id, 9);
        assert_eq!(frontiers[0].issue_id, 21);
    }

    #[test]
    fn muse_two_list_two_series_cycle_does_not_stop_unaffected_readers() {
        let contained = ValidatedReadingInputs::contained(muse_inputs(), &BTreeMap::new()).unwrap();
        let problem = contained.graph_problem().expect("cycle is reported");
        assert_eq!(problem.affected_thread_ids, BTreeSet::from([1, 2]));
        assert_eq!(problem.affected_list_ids, BTreeSet::from([1, 2]));
        let frontiers = contained.eligible_frontiers().unwrap();
        assert_eq!(frontiers.len(), 1);
        assert_eq!(frontiers[0].thread_id, 3);
        assert_eq!(frontiers[0].issue_id, 301);
    }

    #[test]
    fn legacy_strict_read_projection_would_return_500_for_the_incident_fixtures() {
        // The former read mapping used `validated`, which turns either exact
        // fixture into a global 500. The containment endpoints are what keep
        // Roll/Queue/History alive; this pins the failure mode the fixtures
        // reproduce without mocking the validator.
        for fixture in [graph_inputs(), muse_inputs()] {
            let error = crate::option_inputs::validated(fixture)
                .err()
                .expect("the incident fixture must be cyclic");
            assert_eq!(
                error.status(),
                axum::http::StatusCode::INTERNAL_SERVER_ERROR
            );
        }
    }

    pub(super) fn skip_inputs(read: &[i32], list_entries: &[i32]) -> OptionInputs {
        OptionInputs {
            core: CoreReadingInputs {
                threads: vec![ReadingThread {
                    id: 1,
                    status: "active".into(),
                    title: "Series".into(),
                }],
                issues: (1..=5)
                    .map(|id| ReadingIssue {
                        id,
                        thread_id: 1,
                        position: id,
                        status: if read.contains(&id) { "read" } else { "unread" }.into(),
                        issue_number: id.to_string(),
                        on_sale_date: None,
                    })
                    .collect(),
                stored: vec![StoredThreadEligibility {
                    thread_id: 1,
                    next_issue_id: None,
                    is_blocked: false,
                    queue_position: 1,
                }],
            },
            thread_volumes: BTreeMap::new(),
            lists: vec![ReadingList {
                list_id: 9,
                mode: "strict".into(),
                name: "Sparse list".into(),
                entries: list_entries
                    .iter()
                    .map(|issue_id| ReadingEntry {
                        issue_id: *issue_id,
                        gate: "none".into(),
                        skipped: false,
                    })
                    .collect(),
                overlap_decisions: vec![],
            }],
            prerequisites: vec![],
            excluded_issue_ids: BTreeSet::new(),
            unresolved: vec![],
            roll_tag_filter: None,
            roll_filter_issue_tag_hits: std::collections::BTreeMap::new(),
            as_of_date: None,
        }
    }

    #[test]
    fn strict_list_skipping_issues_never_hides_a_healthy_frontier() {
        // Series #1..#5 with a strict list containing only #1 and #5. After #1
        // is read the frontier is #2, not "no available issue".
        let contained =
            ValidatedReadingInputs::contained(skip_inputs(&[1], &[1, 5]), &BTreeMap::new())
                .unwrap();
        assert!(contained.graph_problem().is_none());
        let frontiers = contained.eligible_frontiers().unwrap();
        assert_eq!(
            frontiers
                .iter()
                .map(|frontier| frontier.issue_id)
                .collect::<Vec<_>>(),
            vec![2]
        );
    }

    #[test]
    fn strict_list_with_an_earlier_gap_offers_the_next_unread_in_series_order() {
        // #1 and #2 are read; a list edge #2 -> #4 must not skip #3.
        let contained =
            ValidatedReadingInputs::contained(skip_inputs(&[1, 2], &[2, 4]), &BTreeMap::new())
                .unwrap();
        assert!(contained.graph_problem().is_none());
        let frontiers = contained.eligible_frontiers().unwrap();
        assert_eq!(
            frontiers
                .iter()
                .map(|frontier| frontier.issue_id)
                .collect::<Vec<_>>(),
            vec![3]
        );
    }

    fn three_mode_inputs(mode: &str) -> OptionInputs {
        use crate::option_inputs::{OptionInputs as OI, ReadingEntry as RE, ReadingList as RL};
        use crate::reading_inputs::{ReadingIssue, ReadingThread};
        let mut inputs = OI::default();
        inputs.core.threads.push(ReadingThread {
            id: 1,
            status: "active".into(),
            title: "A".into(),
        });
        inputs.core.threads.push(ReadingThread {
            id: 2,
            status: "active".into(),
            title: "B".into(),
        });
        // Nonsequential issue numbers: A has #1 and #3, B has #1.
        for (id, thread_id, position, number) in [(11, 1, 1, "1"), (13, 1, 2, "3"), (21, 2, 1, "1")]
        {
            inputs.core.issues.push(ReadingIssue {
                id,
                thread_id,
                position,
                issue_number: number.into(),
                status: "unread".into(),
                on_sale_date: None,
            });
        }
        inputs.lists.push(RL {
            list_id: 99,
            mode: mode.into(),
            name: "Mixed".into(),
            entries: vec![
                RE {
                    issue_id: 13,
                    gate: "none".into(),
                    skipped: false,
                }, // A#3
                RE {
                    issue_id: 21,
                    gate: "none".into(),
                    skipped: false,
                }, // B#1
                RE {
                    issue_id: 11,
                    gate: "none".into(),
                    skipped: false,
                }, // A#1
            ],
            overlap_decisions: vec![],
        });
        inputs
    }

    #[test]
    fn three_modes_define_strict_loose_and_unordered_semantics() {
        // strict A#3,B#1,A#1: exact authored sequence.
        let strict =
            ValidatedReadingInputs::contained(three_mode_inputs("strict"), &BTreeMap::new())
                .unwrap();
        let strict_eval = crate::reading_eligibility::evaluate(&strict).unwrap();
        assert!(strict_eval[&1].eligible); // A#3 is first in strict authored order
        assert!(!strict_eval[&2].eligible); // B#1 blocked until A#3 is read

        // loose: each series progresses in natural order; series independent.
        let loose = ValidatedReadingInputs::contained(three_mode_inputs("loose"), &BTreeMap::new())
            .unwrap();
        let loose_next = loose.next_unread_by_thread();
        assert_eq!(loose_next.get(&1).copied(), Some(11)); // natural A#1 first
        assert_eq!(loose_next.get(&2).copied(), Some(21)); // B#1 independent
        let loose_eval = crate::reading_eligibility::evaluate(&loose).unwrap();
        assert!(loose_eval[&1].eligible);
        assert!(loose_eval[&2].eligible);
        // A#3 becomes next only after A#1 is read.
        let mut loose_after = three_mode_inputs("loose");
        loose_after.core.issues[0].status = "read".into();
        let loose_after = ValidatedReadingInputs::contained(loose_after, &BTreeMap::new()).unwrap();
        assert_eq!(
            loose_after.next_unread_by_thread().get(&1).copied(),
            Some(13)
        );

        // unordered: collection, no positional/natural-series ordering among members.
        let unordered =
            ValidatedReadingInputs::contained(three_mode_inputs("unordered"), &BTreeMap::new())
                .unwrap();
        let unordered_eval = crate::reading_eligibility::evaluate(&unordered).unwrap();
        assert!(unordered_eval[&1].eligible); // A#3 independently eligible
        assert!(unordered_eval[&2].eligible); // B#1 independently eligible
                                              // Both A issues are eligible candidates in unordered mode (frontier picks one, but neither blocked).
                                              // After reading A#3, A#1 remains eligible.
        let mut unordered_after = three_mode_inputs("unordered");
        unordered_after.core.issues[1].status = "read".into(); // A#3 read
        let unordered_after =
            ValidatedReadingInputs::contained(unordered_after, &BTreeMap::new()).unwrap();
        let unordered_after_eval = crate::reading_eligibility::evaluate(&unordered_after).unwrap();
        assert_eq!(
            unordered_after.next_unread_by_thread().get(&1).copied(),
            Some(11)
        );
        assert!(unordered_after_eval[&1].eligible);
    }

    #[test]
    fn unordered_member_is_independent_but_non_members_keep_natural_order() {
        use crate::option_inputs::{OptionInputs as OI, ReadingEntry as RE, ReadingList as RL};
        use crate::reading_inputs::{ReadingIssue, ReadingThread};
        // Series A has 1,2,3 in natural order. Only #2 is in an unordered list.
        // #2 must be independently eligible (no natural-order wait). #3 is a
        // non-member so it still defaults to natural series order (waits for #2).
        let mut inputs = OI::default();
        inputs.core.threads.push(ReadingThread {
            id: 1,
            status: "active".into(),
            title: "A".into(),
        });
        for (id, pos, n) in [(11, 1, "1"), (12, 2, "2"), (13, 3, "3")] {
            inputs.core.issues.push(ReadingIssue {
                id,
                thread_id: 1,
                position: pos,
                issue_number: n.into(),
                status: "unread".into(),
                on_sale_date: None,
            });
        }
        inputs.lists.push(RL {
            list_id: 1,
            mode: "unordered".into(),
            name: "U".into(),
            entries: vec![RE {
                issue_id: 12,
                gate: "none".into(),
                skipped: false,
            }],
            overlap_decisions: vec![],
        });
        let v = ValidatedReadingInputs::contained(inputs.clone(), &BTreeMap::new()).unwrap();
        let eval = crate::reading_eligibility::evaluate(&v).unwrap();
        assert_eq!(v.next_unread_by_thread().get(&1).copied(), Some(11));
        assert!(eval[&1].eligible);
        // The graph must not keep a natural-order edge targeting the unordered
        // member (#2), and must keep the member-to-non-member edge, so the
        // non-member (#3) keeps natural series order behind #2.
        let edges = v.unsatisfied_edges().unwrap();
        assert!(
            !edges.iter().any(|edge| edge.target_issue_id == 12),
            "unordered member must not gain a natural-order predecessor edge"
        );
        assert!(
            edges
                .iter()
                .any(|edge| edge.source_issue_id == 12 && edge.target_issue_id == 13),
            "non-member must keep natural series order"
        );
        // Read #1: the frontier advances to the unordered member #2. If the
        // natural-order edge still targeted the member, #2 would be blocked by
        // #1 here; the unordered list keeps #2 independently eligible.
        let mut after_first = inputs;
        after_first.core.issues[0].status = "read".into();
        let v2 = ValidatedReadingInputs::contained(after_first, &BTreeMap::new()).unwrap();
        let eval2 = crate::reading_eligibility::evaluate(&v2).unwrap();
        assert_eq!(v2.next_unread_by_thread().get(&1).copied(), Some(12));
        assert!(
            eval2[&1].eligible,
            "unordered member must not wait for natural predecessor"
        );
    }

    #[test]
    fn unordered_mode_respects_explicit_gates_and_strict_precedence() {
        use crate::option_inputs::{OptionInputs as OI, ReadingEntry as RE, ReadingList as RL};
        use crate::reading_inputs::{ReadingIssue, ReadingThread};
        // Unordered list with an explicit hold gate: gate still applies.
        let mut inputs = OI::default();
        inputs.core.threads.push(ReadingThread {
            id: 1,
            status: "active".into(),
            title: "A".into(),
        });
        for (id, pos, n) in [(11, 1, "1"), (12, 2, "2")] {
            inputs.core.issues.push(ReadingIssue {
                id,
                thread_id: 1,
                position: pos,
                issue_number: n.into(),
                status: "unread".into(),
                on_sale_date: None,
            });
        }
        inputs.lists.push(RL {
            list_id: 1,
            mode: "unordered".into(),
            name: "U".into(),
            entries: vec![
                RE {
                    issue_id: 11,
                    gate: "hold".into(),
                    skipped: false,
                },
                RE {
                    issue_id: 12,
                    gate: "none".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![],
        });
        let v = ValidatedReadingInputs::contained(inputs, &BTreeMap::new()).unwrap();
        let eval = crate::reading_eligibility::evaluate(&v).unwrap();
        assert!(eval[&1].eligible); // issue 11 is frontier and not blocked by its own hold
                                    // After reading 11, hold blocks 12 until hold source is satisfied? hold means earlier unread hold blocks later.
                                    // Simpler: after_previous gate blocks.
        let mut inputs2 = OI::default();
        inputs2.core.threads.push(ReadingThread {
            id: 1,
            status: "active".into(),
            title: "A".into(),
        });
        inputs2.core.threads.push(ReadingThread {
            id: 2,
            status: "active".into(),
            title: "B".into(),
        });
        inputs2.core.issues.push(ReadingIssue {
            id: 11,
            thread_id: 1,
            position: 1,
            issue_number: "1".into(),
            status: "unread".into(),
            on_sale_date: None,
        });
        inputs2.core.issues.push(ReadingIssue {
            id: 21,
            thread_id: 2,
            position: 1,
            issue_number: "1".into(),
            status: "unread".into(),
            on_sale_date: None,
        });
        inputs2.lists.push(RL {
            list_id: 2,
            mode: "unordered".into(),
            name: "U2".into(),
            entries: vec![
                RE {
                    issue_id: 11,
                    gate: "none".into(),
                    skipped: false,
                },
                RE {
                    issue_id: 21,
                    gate: "after_previous".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![],
        });
        let v2 = ValidatedReadingInputs::contained(inputs2, &BTreeMap::new()).unwrap();
        let eval2 = crate::reading_eligibility::evaluate(&v2).unwrap();
        assert!(eval2[&1].eligible);
        assert!(!eval2[&2].eligible); // after_previous gate still applies in unordered

        // Strict precedence over unordered: issue in unordered and also in strict list remains blocked by strict.
        let mut inputs3 = OI::default();
        inputs3.core.threads.push(ReadingThread {
            id: 1,
            status: "active".into(),
            title: "A".into(),
        });
        inputs3.core.threads.push(ReadingThread {
            id: 2,
            status: "active".into(),
            title: "B".into(),
        });
        for (id, thread_id, pos, n) in [(11, 1, 1, "1"), (12, 1, 2, "2"), (21, 2, 1, "1")] {
            inputs3.core.issues.push(ReadingIssue {
                id,
                thread_id,
                position: pos,
                issue_number: n.into(),
                status: "unread".into(),
                on_sale_date: None,
            });
        }
        // strict list requires 11 before 12
        inputs3.lists.push(RL {
            list_id: 10,
            mode: "strict".into(),
            name: "Strict".into(),
            entries: vec![
                RE {
                    issue_id: 11,
                    gate: "none".into(),
                    skipped: false,
                },
                RE {
                    issue_id: 12,
                    gate: "none".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![],
        });
        // unordered list includes 12 and 21 (would suggest independent) but must not override strict
        inputs3.lists.push(RL {
            list_id: 11,
            mode: "unordered".into(),
            name: "Unordered".into(),
            entries: vec![
                RE {
                    issue_id: 12,
                    gate: "none".into(),
                    skipped: false,
                },
                RE {
                    issue_id: 21,
                    gate: "none".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![],
        });
        let v3 = ValidatedReadingInputs::contained(inputs3.clone(), &BTreeMap::new()).unwrap();
        let eval3 = crate::reading_eligibility::evaluate(&v3).unwrap();
        assert_eq!(v3.next_unread_by_thread().get(&1).copied(), Some(11));
        assert!(eval3[&1].eligible);
        assert!(eval3[&2].eligible); // B is independent
                                     // A#2 is not frontier until A#1 read, and strict still governs.
        let mut inputs3b = inputs3.clone();
        inputs3b.core.issues[0].status = "read".into(); // A#1 read
        let v3b = ValidatedReadingInputs::contained(inputs3b, &BTreeMap::new()).unwrap();
        let eval3b = crate::reading_eligibility::evaluate(&v3b).unwrap();
        assert_eq!(v3b.next_unread_by_thread().get(&1).copied(), Some(12));
        assert!(eval3b[&1].eligible);
    }

    #[test]
    fn prerequisite_from_a_cyclic_source_still_blocks_a_healthy_target() {
        let mut source = graph_inputs();
        source.prerequisites.push(OptionPrerequisite {
            prerequisite_id: 77,
            source_issue_id: 11,
            target_issue_id: 21,
            origin: "reader".into(),
            provenance: vec![],
        });
        let contained = ValidatedReadingInputs::contained(source, &BTreeMap::new()).unwrap();
        assert!(contained.graph_problem().is_some());
        // Issue 11 is unread inside the cycle, so its explicit prerequisite
        // must keep the healthy target blocked rather than silently dropping it.
        assert!(contained
            .eligible_frontiers()
            .unwrap()
            .iter()
            .all(|frontier| frontier.issue_id != 21));
    }

    #[test]
    fn healthy_graph_has_no_problem_and_is_not_filtered() {
        let mut source = graph_inputs();
        // Keep the strict order and the series order consistent.
        source.prerequisites.clear();
        source.lists[0].entries = vec![
            ReadingEntry {
                issue_id: 11,
                gate: "none".into(),
                skipped: false,
            },
            ReadingEntry {
                issue_id: 14,
                gate: "none".into(),
                skipped: false,
            },
        ];
        let contained = ValidatedReadingInputs::contained(source, &BTreeMap::new()).unwrap();
        assert!(contained.graph_problem().is_none());
        let frontiers = contained.eligible_frontiers().unwrap();
        assert_eq!(
            frontiers
                .iter()
                .map(|frontier| frontier.issue_id)
                .collect::<Vec<_>>(),
            vec![11, 21]
        );
    }

    #[test]
    fn after_previous_skips_excluded_predecessor_in_constraints() {
        // Issue #4199: after_previous must wait for the immediately preceding
        // *included* entry. An excluded predecessor is skipped.
        let mut source = inputs();
        source.core.threads[0].status = "active".into();
        // issues: 12(read,excluded), 13(unread) exist; add 14,15
        source.core.issues.push(ReadingIssue {
            id: 14,
            thread_id: 8,
            position: 3,
            status: "unread".into(),
            issue_number: "3".into(),
            on_sale_date: None,
        });
        source.core.issues.push(ReadingIssue {
            id: 15,
            thread_id: 8,
            position: 4,
            status: "unread".into(),
            issue_number: "4".into(),
            on_sale_date: None,
        });
        source.core.stored = vec![StoredThreadEligibility {
            thread_id: 8,
            next_issue_id: None,
            is_blocked: false,
            queue_position: 1,
        }];
        // Exclude issue 14 (middle), 12 already excluded by inputs()
        source.excluded_issue_ids.insert(14);
        source.lists.push(ReadingList {
            list_id: 99,
            mode: "loose".into(),
            name: "Loose".into(),
            entries: vec![
                ReadingEntry {
                    issue_id: 13,
                    gate: "none".into(),
                    skipped: false,
                },
                ReadingEntry {
                    issue_id: 14,
                    gate: "none".into(),
                    skipped: false,
                }, // excluded
                ReadingEntry {
                    issue_id: 15,
                    gate: "after_previous".into(),
                    skipped: false,
                },
            ],
            overlap_decisions: vec![],
        });
        let contained = ValidatedReadingInputs::contained(source, &BTreeMap::new()).unwrap();
        assert!(contained.graph_problem().is_none());
        let frontiers = contained.eligible_frontiers().unwrap();
        // 13 is unread and unblocked; 15 waits for 13 (skipping excluded 14)
        assert_eq!(
            frontiers.iter().map(|f| f.issue_id).collect::<Vec<_>>(),
            vec![13]
        );
    }
}
#[cfg(test)]
mod after_previous_tests;
#[cfg(test)]
mod release_gate_tests;

#[cfg(test)]
mod authored_frontier_tests;
