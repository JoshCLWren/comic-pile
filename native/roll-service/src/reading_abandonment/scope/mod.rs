//! Pure scope computation for Reading List abandonment (#6745).
//!
//! The canonical Reading List inputs are already owner-scoped and validated by
//! the shared loader. This module only decides which series are abandoned as a
//! whole (no conflicting commitment) and which are issue-scoped because another
//! personal list, plan or genuine prerequisite still depends on them. No title
//! inference and no second eligibility evaluator are involved.

use crate::ApiError;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(crate) struct ScopeEntry {
    pub entry_id: i32,
    pub issue_id: i32,
    pub thread_id: i32,
    pub position: i32,
    pub skipped: bool,
    pub gate: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ScopeIssue {
    pub issue_id: i32,
    pub thread_id: i32,
    pub status: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Commitment {
    pub kind: String,
    pub id: i32,
    pub name: String,
    pub issue_id: i32,
    pub thread_id: i32,
}

#[derive(Debug, Clone)]
pub(crate) struct ScopeInput {
    pub list_id: i32,
    pub list_name: String,
    pub list_mode: String,
    pub entries: Vec<ScopeEntry>,
    pub issues: Vec<ScopeIssue>,
    pub threads: BTreeMap<i32, String>,
    pub commitments: Vec<Commitment>,
    pub prerequisites: Vec<(i32, i32)>,
    pub excluded_issue_ids: BTreeSet<i32>,
    /// When Some, the whole-list scope is an unstarted personal adoption that
    /// should be discarded rather than reversibly stopped.
    pub discard_generation: Option<DiscardGeneration>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SharedCommitment {
    pub kind: String,
    pub id: i32,
    pub name: String,
    pub issue_count: i32,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct AffectedList {
    pub id: i32,
    pub name: String,
    pub is_source: bool,
    pub shared_issue_count: i32,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SeriesScope {
    pub thread_id: i32,
    pub series_title: String,
    pub scope: String,
    /// Issues in scope (affected unread issues).
    pub issue_ids: Vec<i32>,
    /// Issues that receive a durable collection exclusion.
    pub excluded_issue_ids: Vec<i32>,
    /// Issues left readable for another commitment even though their source
    /// list entry is abandoned.
    pub protected_issue_ids: Vec<i32>,
    pub off_list_issue_count: i32,
    pub list_entry_ids: Vec<i32>,
    pub shared_commitments: Vec<SharedCommitment>,
    pub protected: bool,
}

/// Opaque adoption-generation identity for an unstarted whole-list discard.
/// Included in the scope hash so an intervening read or a different adoption
/// generation cannot silently change a discard into a reversible stop.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct DiscardGeneration {
    pub source_list_id: i32,
    pub list_id: i32,
    pub adoption_id: i32,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ComputedScope {
    pub mode: String,
    pub anchor_issue_id: Option<i32>,
    pub scope_hash: String,
    pub series: Vec<SeriesScope>,
    pub affected_lists: Vec<AffectedList>,
    pub shared_commitments: Vec<SharedCommitment>,
    /// Downstream issues reachable through genuine dependency edges but not
    /// abandoned because they are not in the selected list scope.
    pub reachable_issue_ids: Vec<i32>,
    /// True when a whole-list End of an unstarted personal adoption should
    /// discard the adoption instead of creating a reversible stop.
    pub discards_unstarted_adoption: bool,
    /// Present only for a discard preview/commit; identifies the adoption
    /// generation the discard applies to.
    pub discard_generation: Option<DiscardGeneration>,
}

impl ComputedScope {
    pub(crate) fn unread_issue_count(&self) -> i32 {
        self.series.iter().map(|s| s.issue_ids.len() as i32).sum()
    }
    pub(crate) fn whole_series_count(&self) -> i32 {
        self.series.iter().filter(|s| s.scope == "series").count() as i32
    }
    pub(crate) fn issue_scoped_count(&self) -> i32 {
        self.series.iter().filter(|s| s.scope == "issue").count() as i32
    }
    pub(crate) fn protected_series_count(&self) -> i32 {
        self.series.iter().filter(|s| s.protected).count() as i32
    }
    pub(crate) fn protected_issue_count(&self) -> i32 {
        self.series
            .iter()
            .map(|s| s.protected_issue_ids.len() as i32)
            .sum()
    }
}

fn unread(issue: &ScopeIssue, excluded: &BTreeSet<i32>) -> bool {
    issue.status != "read" && !excluded.contains(&issue.issue_id)
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn scope_hash(list_id: i32, scope: &ComputedScope) -> String {
    let mut hasher = Sha256::new();
    // Re-adoption can reuse every issue and thread. A whole-list preview
    // belongs to the original personal list, not another identical selection.
    if scope.mode == "whole_list" {
        hasher.update(b"whole-list-v2:");
        hasher.update(list_id.to_be_bytes());
    }
    hasher.update(scope.mode.as_bytes());
    hasher.update(b"|");
    hasher.update(scope.anchor_issue_id.unwrap_or(0).to_string().as_bytes());
    hasher.update(b"|discard:");
    hasher.update(if scope.discards_unstarted_adoption {
        b"1"
    } else {
        b"0"
    });
    if let Some(generation) = &scope.discard_generation {
        hasher.update(b"|gen:");
        hasher.update(generation.source_list_id.to_string().as_bytes());
        hasher.update(b":");
        hasher.update(generation.list_id.to_string().as_bytes());
        hasher.update(b":");
        hasher.update(generation.adoption_id.to_string().as_bytes());
    }
    for series in &scope.series {
        hasher.update(b"|");
        hasher.update(series.thread_id.to_string().as_bytes());
        hasher.update(b":");
        hasher.update(series.scope.as_bytes());
        hasher.update(b":");
        for issue_id in &series.issue_ids {
            hasher.update(issue_id.to_string().as_bytes());
            hasher.update(b",");
        }
    }
    hex(&hasher.finalize())
}

/// Select the list entries in scope for the requested mode.
fn selected_entries<'a>(
    input: &'a ScopeInput,
    mode: &str,
    anchor: Option<i32>,
) -> Result<Vec<&'a ScopeEntry>, ApiError> {
    let active: Vec<&ScopeEntry> = input
        .entries
        .iter()
        .filter(|entry| !entry.skipped)
        .collect();
    match mode {
        // Contract: whole_list has no anchor (the durable CHECK constraint
        // requires anchor_issue_id IS NULL for it). Supplying one is a
        // client error, symmetric with branch mode requiring an anchor:
        // silently discarding a supplied anchor would mask client bugs.
        "whole_list" => {
            if anchor.is_some() {
                return Err(ApiError::BadRequest(
                    "anchor_issue_id must be omitted for whole_list mode".to_string(),
                ));
            }
            Ok(active)
        }
        "branch" => {
            let anchor = anchor.ok_or_else(|| {
                ApiError::BadRequest("anchor_issue_id is required for branch mode".to_string())
            })?;
            let anchor_entry = active
                .iter()
                .find(|entry| entry.issue_id == anchor)
                .copied()
                .ok_or_else(|| {
                    ApiError::BadRequest(
                        "anchor_issue_id must be an active entry of this Reading List".to_string(),
                    )
                })?;
            if input.list_mode == "strict" {
                return Ok(active
                    .into_iter()
                    .filter(|entry| entry.position >= anchor_entry.position)
                    .collect());
            }
            // Loose context: follow the stored gates (after_previous / hold)
            // from the anchor instead of treating unrelated list adjacency as
            // a dependency. Dependency targets are handled by the closure.
            let mut selected: BTreeSet<i32> = BTreeSet::from([anchor_entry.issue_id]);
            let mut selected_entries: Vec<&ScopeEntry> = vec![anchor_entry];
            let mut hold_selected = anchor_entry.gate == "hold";
            let mut previous_selected = true;
            for entry in active
                .iter()
                .filter(|entry| entry.position > anchor_entry.position)
            {
                let gated = match entry.gate.as_str() {
                    "after_previous" => previous_selected,
                    "hold" => false,
                    _ => hold_selected,
                };
                if gated {
                    selected.insert(entry.issue_id);
                    selected_entries.push(entry);
                }
                previous_selected = selected.contains(&entry.issue_id);
                if entry.gate == "hold" {
                    hold_selected = selected.contains(&entry.issue_id);
                }
            }
            Ok(selected_entries)
        }
        _ => Err(ApiError::BadRequest(
            "mode must be whole_list or branch".to_string(),
        )),
    }
}

fn dependency_closure(selected: &BTreeSet<i32>, prerequisites: &[(i32, i32)]) -> BTreeSet<i32> {
    let mut closure = selected.clone();
    loop {
        let mut changed = false;
        for (source, target) in prerequisites {
            if closure.contains(source) && closure.insert(*target) {
                changed = true;
            }
        }
        if !changed {
            return closure;
        }
    }
}

/// Compute the exact abandonment scope. Callers pass already owner-scoped
/// canonical inputs; this function never reads the database.
pub(crate) fn compute(
    input: &ScopeInput,
    mode: &str,
    anchor: Option<i32>,
) -> Result<ComputedScope, ApiError> {
    let entries = selected_entries(input, mode, anchor)?;
    let issue_by_id: BTreeMap<i32, &ScopeIssue> = input
        .issues
        .iter()
        .map(|issue| (issue.issue_id, issue))
        .collect();
    let base_selected: BTreeSet<i32> = entries
        .iter()
        .filter(|entry| issue_by_id.contains_key(&entry.issue_id))
        .map(|entry| entry.issue_id)
        .collect();
    if base_selected.is_empty() {
        return Err(ApiError::BadRequest(
            "the selected scope contains no readable issues".to_string(),
        ));
    }
    let mut closure = dependency_closure(&base_selected, &input.prerequisites);
    closure.retain(|issue_id| issue_by_id.contains_key(issue_id));

    let mut by_thread: BTreeMap<i32, Vec<&ScopeEntry>> = BTreeMap::new();
    for entry in &entries {
        if base_selected.contains(&entry.issue_id) {
            by_thread.entry(entry.thread_id).or_default().push(entry);
        }
    }

    let list_commitments: Vec<&Commitment> = input
        .commitments
        .iter()
        .filter(|commitment| commitment.kind == "reading_list")
        .collect();

    let mut series_out = Vec::new();
    for (thread_id, thread_entries) in by_thread {
        let selected_issues: BTreeSet<i32> =
            thread_entries.iter().map(|entry| entry.issue_id).collect();
        let thread_issues: Vec<&ScopeIssue> = input
            .issues
            .iter()
            .filter(|issue| issue.thread_id == thread_id)
            .collect();
        let unread_all: Vec<i32> = thread_issues
            .iter()
            .filter(|issue| unread(issue, &input.excluded_issue_ids))
            .map(|issue| issue.issue_id)
            .collect();
        let selected_unread: Vec<i32> = unread_all
            .iter()
            .copied()
            .filter(|issue_id| selected_issues.contains(issue_id))
            .collect();
        if selected_unread.is_empty() {
            continue;
        }

        let commitments: Vec<&Commitment> = input
            .commitments
            .iter()
            .filter(|commitment| commitment.thread_id == thread_id)
            .collect();
        let has_commitment = !commitments.is_empty();
        let crossing_prerequisite = input.prerequisites.iter().any(|(source, target)| {
            let (source, target) = (issue_by_id.get(source), issue_by_id.get(target));
            let (Some(source), Some(target)) = (source, target) else {
                return false;
            };
            if !unread(source, &input.excluded_issue_ids)
                && !unread(target, &input.excluded_issue_ids)
            {
                return false;
            }
            let touches_thread = source.thread_id == thread_id || target.thread_id == thread_id;
            if !touches_thread {
                return false;
            }
            let other = if source.thread_id == thread_id {
                target.issue_id
            } else {
                source.issue_id
            };
            !base_selected.contains(&other)
        });
        let unselected_list_unread = thread_issues.iter().any(|issue| {
            issue.thread_id == thread_id
                && unread(issue, &input.excluded_issue_ids)
                && !selected_issues.contains(&issue.issue_id)
                && input
                    .entries
                    .iter()
                    .any(|entry| entry.issue_id == issue.issue_id && !entry.skipped)
        });
        let protected = has_commitment || crossing_prerequisite || unselected_list_unread;
        let scope = if protected { "issue" } else { "series" };
        let issue_ids = if protected {
            selected_unread.clone()
        } else {
            unread_all.clone()
        };
        let protected_issue_ids: Vec<i32> = if protected {
            selected_unread
                .iter()
                .copied()
                .filter(|issue_id| {
                    input.commitments.iter().any(|commitment| {
                        commitment.thread_id == thread_id
                            && commitment.issue_id == *issue_id
                            && !(commitment.kind == "reading_list"
                                && commitment.id == input.list_id)
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let excluded_issue_ids = if protected {
            selected_unread
                .iter()
                .copied()
                .filter(|issue_id| !protected_issue_ids.contains(issue_id))
                .collect()
        } else {
            issue_ids.clone()
        };
        let off_list_issue_count = issue_ids
            .iter()
            .filter(|issue_id| {
                !thread_entries
                    .iter()
                    .any(|entry| entry.issue_id == **issue_id)
            })
            .count() as i32;
        let list_entry_ids: Vec<i32> = thread_entries
            .iter()
            .filter(|entry| issue_ids.contains(&entry.issue_id))
            .map(|entry| entry.entry_id)
            .collect();

        let mut grouped: BTreeMap<(String, i32, String), BTreeSet<i32>> = BTreeMap::new();
        for commitment in &commitments {
            grouped
                .entry((
                    commitment.kind.clone(),
                    commitment.id,
                    commitment.name.clone(),
                ))
                .or_default()
                .insert(commitment.issue_id);
        }
        let shared_commitments = grouped
            .into_iter()
            .map(|((kind, id, name), issues)| SharedCommitment {
                kind,
                id,
                name,
                issue_count: issues.len() as i32,
            })
            .collect();

        series_out.push(SeriesScope {
            thread_id,
            series_title: input
                .threads
                .get(&thread_id)
                .cloned()
                .unwrap_or_else(|| "Series".to_string()),
            scope: scope.to_string(),
            issue_ids,
            excluded_issue_ids,
            protected_issue_ids,
            off_list_issue_count,
            list_entry_ids,
            shared_commitments,
            protected,
        });
    }
    if series_out.is_empty() {
        return Err(ApiError::BadRequest(
            "the selected scope contains no unread issues".to_string(),
        ));
    }
    series_out.sort_by_key(|series| series.thread_id);

    let mut affected: BTreeMap<i32, (String, BTreeSet<i32>, bool)> = BTreeMap::new();
    affected.insert(
        input.list_id,
        (input.list_name.clone(), BTreeSet::new(), true),
    );
    for commitment in &list_commitments {
        affected
            .entry(commitment.id)
            .or_insert_with(|| (commitment.name.clone(), BTreeSet::new(), false))
            .1
            .insert(commitment.issue_id);
    }
    let affected_lists = affected
        .into_iter()
        .map(|(id, (name, issues, is_source))| AffectedList {
            id,
            name,
            is_source,
            shared_issue_count: issues.len() as i32,
        })
        .collect();

    let mut shared: BTreeMap<(String, i32, String), BTreeSet<i32>> = BTreeMap::new();
    for series in &series_out {
        for commitment in &input.commitments {
            if commitment.thread_id == series.thread_id {
                shared
                    .entry((
                        commitment.kind.clone(),
                        commitment.id,
                        commitment.name.clone(),
                    ))
                    .or_default()
                    .insert(commitment.issue_id);
            }
        }
    }
    let shared_commitments = shared
        .into_iter()
        .map(|((kind, id, name), issues)| SharedCommitment {
            kind,
            id,
            name,
            issue_count: issues.len() as i32,
        })
        .collect();

    let discards_unstarted_adoption =
        mode == "whole_list" && input.discard_generation.is_some();
    let discard_generation = if discards_unstarted_adoption {
        input.discard_generation.clone()
    } else {
        None
    };
    let mut result = ComputedScope {
        mode: mode.to_string(),
        anchor_issue_id: anchor,
        scope_hash: String::new(),
        series: series_out,
        affected_lists,
        shared_commitments,
        reachable_issue_ids: closure.difference(&base_selected).copied().collect(),
        discards_unstarted_adoption,
        discard_generation,
    };
    result.scope_hash = scope_hash(input.list_id, &result);
    Ok(result)
}

#[cfg(test)]
mod tests;
