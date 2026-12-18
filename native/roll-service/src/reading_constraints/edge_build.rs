//! Bounded constraint-edge materialization.
//!
//! Edge construction charges every issue/entry/edge examination to a
//! [`recovery_bounds::GraphMaterializationBudget`] before inserting, so an
//! over-budget graph stops at the canonical cap instead of building the
//! full edge set first. See `reading_constraints` for the strict/contained
//! callers that consume [`EdgeBuildError`].
use super::recovery_bounds;
use super::{
    authoritative_prerequisites, label, ConstraintEdge, Snapshot, ValidationError, MAX_GRAPH_EDGES,
    MAX_GRAPH_ISSUES, MAX_SNAPSHOT_ENTRIES, MAX_SNAPSHOT_LISTS, MAX_SNAPSHOT_OVERLAPS,
    MAX_SNAPSHOT_PREREQUISITES, MAX_SNAPSHOT_THREADS,
};
use crate::excluded_bypass::bypass_excluded_edges;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Upstream materialization failure: the graph exceeded its checked work
/// budget before the edge set was complete. Strict validation maps this to
/// a contract rejection; read containment degrades fail-closed from the
/// counters instead of running the unbounded canonical scan.
#[derive(Debug)]
pub(super) enum EdgeBuildError {
    Budget(recovery_bounds::GraphMaterializationBudget),
    Invalid(ValidationError),
}
impl From<ValidationError> for EdgeBuildError {
    fn from(error: ValidationError) -> Self {
        Self::Invalid(error)
    }
}
pub(super) fn budget_error(budget: &recovery_bounds::GraphMaterializationBudget) -> EdgeBuildError {
    EdgeBuildError::Budget(*budget)
}
pub(super) fn insert_edge(
    edges: &mut BTreeSet<ConstraintEdge>,
    edge: ConstraintEdge,
    budget: &mut recovery_bounds::GraphMaterializationBudget,
) -> Result<(), EdgeBuildError> {
    if edges.len() >= MAX_GRAPH_EDGES {
        budget.truncated = true;
        return Err(budget_error(budget));
    }
    if !budget.follow_edge() {
        return Err(budget_error(budget));
    }
    edges.insert(edge);
    Ok(())
}
/// Length-only pre-check (checked arithmetic, no scan of entries beyond the
/// list headers) so an over-budget snapshot is rejected/degraded before
/// `check_references` or any map/edge materialization runs.
pub(super) fn snapshot_exceeds_graph_budget(
    snapshot: &Snapshot,
    budget: &mut recovery_bounds::GraphMaterializationBudget,
) -> bool {
    if snapshot.issues.len() > MAX_GRAPH_ISSUES
        || snapshot.threads.len() > MAX_SNAPSHOT_THREADS
        || snapshot.lists.len() > MAX_SNAPSHOT_LISTS
        || snapshot.prerequisites.len() > MAX_SNAPSHOT_PREREQUISITES
    {
        budget.truncated = true;
        return true;
    }
    let (mut entries, mut overlaps) = (0usize, 0usize);
    for list in &snapshot.lists {
        entries = entries.saturating_add(list.entries.len());
        overlaps = overlaps.saturating_add(list.overlap_decisions.len());
        if entries > MAX_SNAPSHOT_ENTRIES || overlaps > MAX_SNAPSHOT_OVERLAPS {
            budget.truncated = true;
            return true;
        }
    }
    false
}
pub(super) fn strict_covers(
    index: usize,
    volumes: &[Option<&str>],
    waiting: &HashMap<&str, HashSet<&str>>,
    budget: &mut recovery_bounds::GraphMaterializationBudget,
) -> Result<Vec<usize>, EdgeBuildError> {
    let empty = HashSet::new();
    let target_waiting = volumes[index]
        .and_then(|v| waiting.get(v))
        .unwrap_or(&empty);
    let mut covers = vec![];
    let mut intersection: Option<HashSet<&str>> = None;
    for position in (0..index).rev() {
        if !budget.follow_edge() {
            return Err(budget_error(budget));
        }
        let volume = volumes[position];
        if volume.is_some_and(|v| target_waiting.contains(v)) {
            continue;
        }
        if intersection
            .as_ref()
            .is_none_or(|set| volume.is_some_and(|v| set.contains(v)))
        {
            covers.push(position);
        }
        let wait_for = volume.and_then(|v| waiting.get(v)).unwrap_or(&empty);
        intersection = Some(match intersection {
            None => wait_for.clone(),
            Some(set) => set.intersection(wait_for).copied().collect(),
        });
        let Some(current) = intersection.as_ref() else {
            continue;
        };
        if current.difference(target_waiting).next().is_none() {
            break;
        }
    }
    Ok(covers)
}
/// A stable Kahn pass prefers natural succession whenever possible. Only
/// when every ready issue is waiting for a natural predecessor do we break
/// a soft edge, at an authored source that can unlock the stalled order.
/// No authored edge is removed. Residual authored cycles are left intact
/// for canonical validation/containment. Each adjacency is visited O(1)
/// times, including on very long, interleaved lists.
fn add_series_fallbacks(
    mut by_thread: BTreeMap<i32, Vec<(i32, i32)>>,
    threads: &HashMap<i32, &super::Thread>,
    strict_members: &HashSet<i32>,
    unordered_members: &HashSet<i32>,
    requested_order: Option<i32>,
    edges: &mut BTreeSet<ConstraintEdge>,
    budget: &mut recovery_bounds::GraphMaterializationBudget,
) -> Result<(), EdgeBuildError> {
    let mut keys = HashMap::new();
    let mut previous = HashMap::new();
    let mut following = HashMap::new();
    let mut curated = Vec::new();
    for (&thread, issues) in &mut by_thread {
        issues.sort_unstable();
        let origin = format!(
            "Thread {} series order",
            label(&threads[&thread].name, thread)
        );
        for &(position, id) in issues.iter() {
            keys.insert(id, (thread, position, id));
        }
        let has_strict = issues.iter().any(|&(_, id)| strict_members.contains(&id));
        let has_unordered = issues
            .iter()
            .any(|&(_, id)| unordered_members.contains(&id));
        if requested_order == Some(thread) {
            for pair in issues.windows(2) {
                insert_edge(
                    edges,
                    ConstraintEdge::new(pair[0].1, pair[1].1, &origin),
                    budget,
                )?;
            }
        } else if has_strict {
            // When a thread has strict members, build curated fallbacks but
            // exempt unordered-only members from natural-series predecessor/
            // successor bookkeeping so they remain independently eligible.
            for pair in issues.windows(2) {
                let (source, target) = (pair[0].1, pair[1].1);
                if unordered_members.contains(&target) {
                    continue;
                }
                previous.insert(target, source);
                following.insert(source, target);
            }
            curated.push((origin, issues.as_slice()));
        } else if has_unordered {
            // Unordered lists introduce no natural-series ordering for their
            // members. Skip series edges whose target is an unordered member so
            // members remain independently eligible; keep natural-order edges
            // that constrain non-members (including non-members after a member).
            for pair in issues.windows(2) {
                let (_source, target) = (pair[0].1, pair[1].1);
                if unordered_members.contains(&target) {
                    continue;
                }
                insert_edge(
                    edges,
                    ConstraintEdge::new(pair[0].1, pair[1].1, &origin),
                    budget,
                )?;
            }
        } else {
            for pair in issues.windows(2) {
                insert_edge(
                    edges,
                    ConstraintEdge::new(pair[0].1, pair[1].1, &origin),
                    budget,
                )?;
            }
        }
    }
    if curated.is_empty() {
        return Ok(());
    }

    let mut outgoing: HashMap<i32, Vec<i32>> = HashMap::new();
    let mut indegree: HashMap<i32, usize> = keys.keys().map(|&id| (id, 0)).collect();
    let mut authored = HashSet::new();
    for edge in edges.iter() {
        if !budget.follow_edge() {
            return Err(budget_error(budget));
        }
        let (source, target) = (edge.source_issue_id, edge.target_issue_id);
        authored.insert((source, target));
        outgoing.entry(source).or_default().push(target);
        *indegree.entry(target).or_default() += 1;
    }
    let mut ready = BTreeSet::new();
    let mut deferred = BTreeSet::new();
    let mut rank = HashMap::new();
    for (&id, &degree) in &indegree {
        if degree == 0 {
            if !previous.contains_key(&id) {
                ready.insert(keys[&id]);
            } else if outgoing.contains_key(&id) {
                deferred.insert(keys[&id]);
            }
        }
    }
    while let Some((_, _, id)) = ready.pop_first().or_else(|| deferred.pop_first()) {
        rank.insert(id, rank.len());
        if let Some(&next) = following.get(&id) {
            if indegree[&next] == 0 && !rank.contains_key(&next) {
                deferred.remove(&keys[&next]);
                ready.insert(keys[&next]);
            }
        }
        for &target in outgoing.get(&id).into_iter().flatten() {
            if !budget.follow_edge() {
                return Err(budget_error(budget));
            }
            let Some(degree) = indegree.get_mut(&target) else {
                return Err(super::invalid("Constraint edge targets an unknown issue").into());
            };
            *degree -= 1;
            if *degree == 0 {
                if previous
                    .get(&target)
                    .is_none_or(|source| rank.contains_key(source))
                {
                    ready.insert(keys[&target]);
                } else if outgoing.contains_key(&target) {
                    deferred.insert(keys[&target]);
                }
            }
        }
    }
    for (origin, issues) in curated {
        for pair in issues.windows(2) {
            let (source, target) = (pair[0].1, pair[1].1);
            // Exempt unordered-only members from natural-series fallback edges
            // so they remain independently eligible per A4.
            if unordered_members.contains(&target) {
                continue;
            }
            if authored.contains(&(source, target))
                || rank
                    .get(&source)
                    .zip(rank.get(&target))
                    .is_some_and(|(a, b)| a < b)
            {
                insert_edge(edges, ConstraintEdge::new(source, target, &origin), budget)?;
            }
        }
    }
    Ok(())
}

pub(super) fn constraint_edges_bounded(
    snapshot: &Snapshot,
    requested_order: Option<i32>,
    budget: &mut recovery_bounds::GraphMaterializationBudget,
) -> Result<BTreeSet<ConstraintEdge>, EdgeBuildError> {
    if snapshot_exceeds_graph_budget(snapshot, budget) {
        return Err(budget_error(budget));
    }
    snapshot.check_references()?;
    let mut edges = BTreeSet::new();
    let mut threads: HashMap<_, _> = HashMap::with_capacity(recovery_bounds::bounded_capacity(
        snapshot.threads.len(),
        MAX_SNAPSHOT_THREADS,
    ));
    for thread in &snapshot.threads {
        if !budget.visit_node() {
            return Err(budget_error(budget));
        }
        threads.insert(thread.thread_id, thread);
    }
    let mut by_thread: BTreeMap<i32, Vec<(i32, i32)>> = BTreeMap::new();
    let mut volumes = HashMap::new();
    for i in &snapshot.issues {
        if !budget.visit_node() {
            return Err(budget_error(budget));
        }
        by_thread
            .entry(i.thread_id)
            .or_default()
            .push((i.position, i.issue_id));
        volumes.insert(
            i.issue_id,
            threads[&i.thread_id].comicvine_volume_id.as_deref(),
        );
    }
    let mut strict_members = HashSet::new();
    let mut unordered_members = HashSet::new();
    for l in &snapshot.lists {
        if !budget.visit_node() {
            return Err(budget_error(budget));
        }
        let entries: Vec<_> = l.entries.iter().filter(|e| !e.skipped).collect();
        let name = label(&l.name, l.list_id);
        if l.mode == "unordered" {
            unordered_members.extend(entries.iter().map(|entry| entry.issue_id));
        }
        if l.mode == "strict" {
            strict_members.extend(entries.iter().map(|entry| entry.issue_id));
            let origin = format!("list {name} strict order");
            let mut waiting: HashMap<&str, HashSet<&str>> = HashMap::new();
            for d in &l.overlap_decisions {
                waiting
                    .entry(&d.continuing_volume_id)
                    .or_default()
                    .insert(&d.waiting_volume_id);
            }
            if waiting.is_empty() {
                for pair in entries.windows(2) {
                    insert_edge(
                        &mut edges,
                        ConstraintEdge::in_list(
                            pair[0].issue_id,
                            pair[1].issue_id,
                            &origin,
                            l.list_id,
                        ),
                        budget,
                    )?;
                }
            } else {
                let entry_volumes: Vec<_> = entries.iter().map(|e| volumes[&e.issue_id]).collect();
                for index in 1..entries.len() {
                    for cover in strict_covers(index, &entry_volumes, &waiting, budget)? {
                        insert_edge(
                            &mut edges,
                            ConstraintEdge::in_list(
                                entries[cover].issue_id,
                                entries[index].issue_id,
                                &origin,
                                l.list_id,
                            ),
                            budget,
                        )?;
                    }
                }
            }
        }
        let mut previous_hold = None;
        let mut since_hold = vec![];
        for (index, entry) in entries.iter().enumerate() {
            if !budget.follow_edge() {
                return Err(budget_error(budget));
            }
            let origin = format!("list {name} hold");
            if let Some(previous) = previous_hold {
                insert_edge(
                    &mut edges,
                    ConstraintEdge::in_list(previous, entry.issue_id, &origin, l.list_id),
                    budget,
                )?;
            }
            if entry.gate == "after_previous" && index > 0 {
                // Skip excluded entries when finding the predecessor for
                // after_previous; every backward examination is charged so
                // a long excluded run cannot rescan the list unboundedly.
                let mut predecessor = None;
                for candidate in entries[..index].iter().rev() {
                    if !budget.follow_edge() {
                        return Err(budget_error(budget));
                    }
                    if !snapshot.excluded_issue_ids.contains(&candidate.issue_id) {
                        predecessor = Some(candidate.issue_id);
                        break;
                    }
                }
                if let Some(pred_issue_id) = predecessor {
                    insert_edge(
                        &mut edges,
                        ConstraintEdge::in_list(
                            pred_issue_id,
                            entry.issue_id,
                            &format!("list {name} after_previous"),
                            l.list_id,
                        ),
                        budget,
                    )?;
                }
            }
            if entry.gate == "hold" {
                for source in since_hold.drain(..) {
                    insert_edge(
                        &mut edges,
                        ConstraintEdge::in_list(source, entry.issue_id, &origin, l.list_id),
                        budget,
                    )?;
                }
                previous_hold = Some(entry.issue_id);
            } else {
                since_hold.push(entry.issue_id);
            }
        }
    }
    for p in authoritative_prerequisites(snapshot) {
        let suffix = if p
            .provenance
            .iter()
            .any(|v| v == "historical classification unknown")
        {
            "; historical classification unknown"
        } else {
            ""
        };
        insert_edge(
            &mut edges,
            ConstraintEdge {
                source_issue_id: p.source_issue_id,
                target_issue_id: p.target_issue_id,
                origin: format!("prerequisite {} ({}{suffix})", p.prerequisite_id, p.origin),
                prerequisite_origin: Some(p.origin.clone()),
                provenance: p.provenance.clone(),
                list_id: None,
            },
            budget,
        )?;
    }
    add_series_fallbacks(
        by_thread,
        &threads,
        &strict_members,
        &unordered_members,
        requested_order,
        &mut edges,
        budget,
    )?;
    // Contract collection-excluded unread nodes exactly as the unbounded
    // builder did (#6744), but over the already budget-bounded edge set and
    // under the same budget: every expansion/insertion is charged before it
    // runs, so the bypass cross product cannot be used to exceed the cap. A
    // budget error here means the contraction was not completed.
    bypass_excluded_edges(
        edges,
        &snapshot.issues,
        &snapshot.excluded_issue_ids,
        budget,
    )
    .map_err(EdgeBuildError::Budget)
}

/// Length-only pre-check on the caller's inputs (checked arithmetic over
/// collection headers, before `Snapshot::from_inputs` clones anything), so
/// an over-budget in-memory graph is rejected/degraded before the snapshot
/// clone, reference scan or edge materialization runs at all.
pub(super) fn inputs_exceed_graph_budget(inputs: &crate::option_inputs::OptionInputs) -> bool {
    if inputs.core.issues.len() > MAX_GRAPH_ISSUES
        || inputs.core.threads.len() > MAX_SNAPSHOT_THREADS
        || inputs.lists.len() > MAX_SNAPSHOT_LISTS
        || inputs.prerequisites.len() > MAX_SNAPSHOT_PREREQUISITES
    {
        return true;
    }
    let (mut entries, mut overlaps) = (0usize, 0usize);
    for list in &inputs.lists {
        entries = entries.saturating_add(list.entries.len());
        overlaps = overlaps.saturating_add(list.overlap_decisions.len());
        if entries > MAX_SNAPSHOT_ENTRIES || overlaps > MAX_SNAPSHOT_OVERLAPS {
            return true;
        }
    }
    false
}
