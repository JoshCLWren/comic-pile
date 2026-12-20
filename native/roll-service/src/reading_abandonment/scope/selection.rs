//! Selection and dependency-closure helpers for abandonment scope computation.

use super::{ScopeEntry, ScopeInput};
use crate::ApiError;
use std::collections::BTreeSet;

/// Select the list entries in scope for the requested mode.
pub(super) fn selected_entries<'a>(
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

pub(super) fn dependency_closure(selected: &BTreeSet<i32>, prerequisites: &[(i32, i32)]) -> BTreeSet<i32> {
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
