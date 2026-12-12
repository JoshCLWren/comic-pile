//! Pure scope types and selection for reading abandonments (#6746).

use super::{bad, ReadingAbandonmentScopeRequest};
use crate::ApiError;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

use super::{
    ReadingAbandonmentAffectedList, ReadingAbandonmentPreview, ReadingAbandonmentSeriesPreview,
};

pub(crate) struct EntryRow {
    pub(crate) id: i32,
    pub(crate) list_id: i32,
    pub(crate) issue_id: i32,
    pub(crate) thread_id: i32,
    pub(crate) position: i32,
    pub(crate) gate: String,
    pub(crate) skipped: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct IssueRow {
    pub(crate) id: i32,
    pub(crate) thread_id: i32,
    pub(crate) status: String,
}

#[derive(Debug, Clone)]
pub(crate) struct SeriesTarget {
    pub(crate) thread_id: i32,
    pub(crate) title: String,
    pub(crate) scope: String,
    pub(crate) issue_ids: Vec<i32>,
    pub(crate) entry_ids_to_skip: Vec<i32>,
    pub(crate) protected: bool,
    pub(crate) shared_list_names: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct Scope {
    pub(crate) mode: String,
    pub(crate) list_id: Option<i32>,
    pub(crate) list_name: Option<String>,
    pub(crate) anchor_issue_id: Option<i32>,
    pub(crate) hash: String,
    pub(crate) already_excluded: bool,
    pub(crate) volumes: BTreeMap<i32, Option<(String, String)>>,
    pub(crate) series: Vec<SeriesTarget>,
    pub(crate) affected_lists: Vec<ReadingAbandonmentAffectedList>,
}

impl Scope {
    pub(crate) fn unread_count(&self) -> i32 {
        self.series.iter().map(|s| s.issue_ids.len() as i32).sum()
    }
    pub(crate) fn protected_count(&self) -> i32 {
        self.series.iter().filter(|s| s.protected).count() as i32
    }
    pub(crate) fn preview(&self) -> ReadingAbandonmentPreview {
        ReadingAbandonmentPreview {
            mode: self.mode.clone(),
            scope_hash: self.hash.clone(),
            already_excluded: self.already_excluded,
            nothing_to_stop: self.series.is_empty(),
            series_count: self.series.len() as i32,
            unread_issue_count: self.unread_count(),
            protected_series_count: self.protected_count(),
            series: self
                .series
                .iter()
                .map(|s| ReadingAbandonmentSeriesPreview {
                    thread_id: s.thread_id,
                    title: s.title.clone(),
                    scope: s.scope.clone(),
                    unread_issue_count: s.issue_ids.len() as i32,
                    protected: s.protected,
                    shared_list_names: s.shared_list_names.clone(),
                })
                .collect(),
            affected_lists: self.affected_lists.clone(),
        }
    }
}

pub(crate) fn validate_positive(value: Option<i32>, field: &str) -> Result<i32, ApiError> {
    match value {
        Some(v) if v > 0 => Ok(v),
        _ => Err(bad(&format!("{field} must be a positive id"))),
    }
}

pub(crate) fn hash_scope(req: &ReadingAbandonmentScopeRequest, series: &[SeriesTarget]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(req.mode.as_bytes());
    hasher.update(
        format!(
            "|{}|{}|{}|{}",
            req.thread_id.unwrap_or(0),
            req.list_id.unwrap_or(0),
            req.anchor_issue_id.unwrap_or(0),
            req.include_protected_series
        )
        .as_bytes(),
    );
    for target in series {
        hasher.update(format!("|{}:{}", target.thread_id, target.scope).as_bytes());
        for issue_id in &target.issue_ids {
            hasher.update(format!("{issue_id},").as_bytes());
        }
        hasher.update(b"#");
        for entry_id in &target.entry_ids_to_skip {
            hasher.update(format!("{entry_id},").as_bytes());
        }
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Pure branch selection shared by loose lists: `after_previous` chains and
/// `hold` groups gate downstream entries; plain adjacency never does.
pub(crate) fn branch_selected<'a>(
    entries: &'a [EntryRow],
    list_mode: &str,
    anchor_issue_id: i32,
) -> Result<Vec<&'a EntryRow>, ApiError> {
    let active: Vec<&EntryRow> = entries.iter().filter(|e| !e.skipped).collect();
    let anchor = active
        .iter()
        .find(|e| e.issue_id == anchor_issue_id)
        .copied()
        .ok_or_else(|| bad("anchor_issue_id must be an active entry of this Reading List"))?;
    if list_mode == "strict" {
        return Ok(active
            .into_iter()
            .filter(|e| e.position >= anchor.position)
            .collect());
    }
    let mut selected: BTreeSet<i32> = BTreeSet::from([anchor.issue_id]);
    let mut out = vec![anchor];
    let mut previous_selected = true;
    let mut hold_selected = false;
    for entry in active.iter().filter(|e| e.position > anchor.position) {
        let gated = match entry.gate.as_str() {
            "after_previous" => previous_selected,
            "hold" => false,
            _ => hold_selected,
        };
        if gated {
            selected.insert(entry.issue_id);
            out.push(entry);
        }
        previous_selected = selected.contains(&entry.issue_id);
        if entry.gate == "hold" {
            hold_selected = selected.contains(&entry.issue_id);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: i32, issue: i32, position: i32, gate: &str) -> EntryRow {
        EntryRow {
            id,
            list_id: 1,
            issue_id: issue,
            thread_id: 7,
            position,
            gate: gate.to_string(),
            skipped: false,
        }
    }

    #[test]
    fn strict_branch_includes_anchor_and_everything_after_it() {
        let entries = vec![
            entry(1, 10, 1, "none"),
            entry(2, 11, 2, "none"),
            entry(3, 12, 3, "none"),
        ];
        let chosen = branch_selected(&entries, "strict", 11).unwrap();
        assert_eq!(
            chosen.iter().map(|e| e.issue_id).collect::<Vec<_>>(),
            vec![11, 12]
        );
    }

    #[test]
    fn loose_branch_does_not_treat_plain_adjacency_as_a_dependency() {
        let entries = vec![
            entry(1, 10, 1, "none"),
            entry(2, 11, 2, "none"),
            entry(3, 12, 3, "none"),
        ];
        let chosen = branch_selected(&entries, "loose", 10).unwrap();
        assert_eq!(
            chosen.iter().map(|e| e.issue_id).collect::<Vec<_>>(),
            vec![10]
        );
        let chained = vec![
            entry(1, 10, 1, "none"),
            entry(2, 11, 2, "after_previous"),
            entry(3, 12, 3, "none"),
        ];
        let chosen = branch_selected(&chained, "loose", 10).unwrap();
        assert_eq!(
            chosen.iter().map(|e| e.issue_id).collect::<Vec<_>>(),
            vec![10, 11]
        );
    }

    #[test]
    fn hash_changes_when_scope_changes() {
        let req = ReadingAbandonmentScopeRequest {
            mode: "series".into(),
            thread_id: Some(7),
            list_id: None,
            anchor_issue_id: None,
            include_protected_series: false,
        };
        let target = SeriesTarget {
            thread_id: 7,
            title: "Black Panther".into(),
            scope: "series".into(),
            issue_ids: vec![13, 14],
            entry_ids_to_skip: vec![1],
            protected: false,
            shared_list_names: vec![],
        };
        let first = hash_scope(&req, std::slice::from_ref(&target));
        let mut changed = target.clone();
        changed.issue_ids.push(15);
        assert_ne!(first, hash_scope(&req, &[changed]));
    }
}
