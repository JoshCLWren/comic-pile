//! Canonical Roll tag-filter evaluation for eligibility.
//!
//! The filter is loaded in the same owner-scoped snapshot query as the rest of
//! the Reading List inputs and applied by the single eligibility evaluator.

use crate::option_inputs::RollTagFilterRow;
use std::collections::BTreeSet;

/// True when the filter row constrains the pool at all.
pub(crate) fn is_active(filter: &RollTagFilterRow) -> bool {
    !filter.include_tag_ids.is_empty() || !filter.exclude_tag_ids.is_empty()
}

/// True when an issue's effective filter-tag hits satisfy the filter.
///
/// `effective_filter_tags` contains only tag ids from the active filter that
/// are effective for the issue (issue/thread/plan assignment, visible to the
/// reader). Exclusion wins over inclusion.
pub(crate) fn matches(filter: &RollTagFilterRow, effective_filter_tags: &BTreeSet<i32>) -> bool {
    if !is_active(filter) {
        return true;
    }
    let has_excluded = filter
        .exclude_tag_ids
        .iter()
        .any(|id| effective_filter_tags.contains(id));
    if has_excluded {
        return false;
    }
    if filter.include_tag_ids.is_empty() {
        return true;
    }
    match filter.include_mode.as_str() {
        "all" => filter
            .include_tag_ids
            .iter()
            .all(|id| effective_filter_tags.contains(id)),
        _ => filter
            .include_tag_ids
            .iter()
            .any(|id| effective_filter_tags.contains(id)),
    }
}
