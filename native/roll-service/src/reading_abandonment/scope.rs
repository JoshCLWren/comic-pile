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
    pub issue_ids: Vec<i32>,
    pub off_list_issue_count: i32,
    pub list_entry_ids: Vec<i32>,
    pub shared_commitments: Vec<SharedCommitment>,
    pub protected: bool,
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

fn scope_hash(scope: &ComputedScope) -> String {
    let mut hasher = Sha256::new();
    hasher.update(scope.mode.as_bytes());
    hasher.update(b"|");
    hasher.update(scope.anchor_issue_id.unwrap_or(0).to_string().as_bytes());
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
    let active: Vec<&ScopeEntry> = input.entries.iter().filter(|entry| !entry.skipped).collect();
    match mode {
        "whole_list" => Ok(active),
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
            let mut hold_selected = false;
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
    let issue_by_id: BTreeMap<i32, &ScopeIssue> =
        input.issues.iter().map(|issue| (issue.issue_id, issue)).collect();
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
    let closure = dependency_closure(&base_selected, &input.prerequisites);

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
        let off_list_issue_count = issue_ids
            .iter()
            .filter(|issue_id| !thread_entries.iter().any(|entry| entry.issue_id == **issue_id))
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

    let mut result = ComputedScope {
        mode: mode.to_string(),
        anchor_issue_id: anchor,
        scope_hash: String::new(),
        series: series_out,
        affected_lists,
        shared_commitments,
        reachable_issue_ids: closure.difference(&base_selected).copied().collect(),
    };
    result.scope_hash = scope_hash(&result);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(id: i32, thread: i32, status: &str) -> ScopeIssue {
        ScopeIssue {
            issue_id: id,
            thread_id: thread,
            status: status.to_string(),
        }
    }

    fn entry(id: i32, issue: i32, thread: i32, position: i32, gate: &str) -> ScopeEntry {
        ScopeEntry {
            entry_id: id,
            issue_id: issue,
            thread_id: thread,
            position,
            skipped: false,
            gate: gate.to_string(),
        }
    }

    fn input() -> ScopeInput {
        ScopeInput {
            list_id: 1,
            list_name: "Authority".into(),
            list_mode: "strict".into(),
            entries: vec![
                entry(10, 100, 7, 1, "none"),
                entry(11, 101, 7, 2, "none"),
                entry(12, 200, 8, 3, "none"),
            ],
            issues: vec![
                issue(100, 7, "unread"),
                issue(101, 7, "unread"),
                issue(102, 7, "read"),
                issue(103, 7, "unread"),
                issue(200, 8, "unread"),
            ],
            threads: BTreeMap::from([(7, "The Authority".to_string()), (8, "Planetary".to_string())]),
            commitments: vec![],
            prerequisites: vec![],
            excluded_issue_ids: BTreeSet::new(),
        }
    }

    #[test]
    fn whole_list_abandons_the_series_and_includes_off_list_unread() {
        let scope = compute(&input(), "whole_list", None).unwrap();
        assert_eq!(scope.series.len(), 2);
        let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
        assert_eq!(authority.scope, "series");
        assert_eq!(authority.issue_ids, vec![100, 101, 103]);
        assert_eq!(authority.off_list_issue_count, 1);
        assert_eq!(authority.list_entry_ids, vec![10, 11]);
    }

    #[test]
    fn another_active_list_protects_the_series_by_default() {
        let mut input = input();
        input.commitments.push(Commitment {
            kind: "reading_list".into(),
            id: 2,
            name: "Shared".into(),
            issue_id: 103,
            thread_id: 7,
        });
        let scope = compute(&input, "whole_list", None).unwrap();
        let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
        assert_eq!(authority.scope, "issue");
        assert!(authority.protected);
        assert_eq!(authority.issue_ids, vec![100, 101]);
        assert_eq!(authority.shared_commitments[0].name, "Shared");
        assert!(scope.affected_lists.iter().any(|l| l.id == 2 && !l.is_source));
    }

    #[test]
    fn branch_anchor_is_inclusive_and_strict_order_selects_downstream() {
        let scope = compute(&input(), "branch", Some(101)).unwrap();
        assert_eq!(scope.anchor_issue_id, Some(101));
        let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
        assert_eq!(authority.issue_ids, vec![101]);
        let planetary = scope.series.iter().find(|s| s.thread_id == 8).unwrap();
        assert_eq!(planetary.issue_ids, vec![200]);
    }

    #[test]
    fn loose_branch_does_not_treat_plain_adjacency_as_a_dependency() {
        let mut input = input();
        input.list_mode = "loose".into();
        let scope = compute(&input, "branch", Some(100)).unwrap();
        let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
        assert_eq!(authority.issue_ids, vec![100]);
        assert!(scope.series.iter().all(|s| s.thread_id != 8));
    }

    #[test]
    fn a_crossing_prerequisite_protects_the_series() {
        let mut input = input();
        input.issues.push(issue(300, 9, "unread"));
        input
            .prerequisites
            .push((101, 300));
        let scope = compute(&input, "whole_list", None).unwrap();
        let authority = scope.series.iter().find(|s| s.thread_id == 7).unwrap();
        assert_eq!(authority.scope, "issue");
        assert_eq!(scope.reachable_issue_ids, vec![300]);
    }

    #[test]
    fn completed_series_with_no_unread_issues_is_untouched() {
        let mut input = input();
        input.entries.push(entry(13, 201, 8, 4, "none"));
        input.issues.push(issue(201, 8, "read"));
        input.issues.retain(|issue| issue.issue_id != 200);
        let scope = compute(&input, "whole_list", None).unwrap();
        assert!(scope.series.iter().all(|s| s.thread_id != 8));
    }

    #[test]
    fn rejected_modes_and_anchors_are_validation_errors() {
        assert!(matches!(
            compute(&input(), "sideways", None),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            compute(&input(), "branch", None),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            compute(&input(), "branch", Some(999)),
            Err(ApiError::BadRequest(_))
        ));
    }
}
