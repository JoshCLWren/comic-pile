//! Preview row classification with an explainable reason (issue #6348).
//!
//! Every row earns exactly one classification, and every classification that is
//! not an automatic match carries a human-readable reason so the mapping surface
//! can tell the reader why a row was left alone and what to do next. Ambiguous
//! rows stay unresolved by construction: only `safe_exact_match` (a unique
//! label-equivalent provider issue) and `already_confirmed` are ever proposed.
//!
//! Split out of `catalog_commit.rs` so the commit flow stays under the
//! repository's file-size ratchet; the classification rules are unchanged.

use std::collections::HashMap;

use serde_json::Value;

use super::{
    dedupe_rows_by_issue, equivalent_label_counts, is_special_issue, issue_label_unidentifiable,
    issue_labels_match, normalized_issue_label, NormalizedIssueLabel,
};

pub(super) fn classify_rows(
    issues: &[Value],
    provider: &str,
    origin_issue_number: &str,
    counts: &mut Value,
) -> Vec<Value> {
    let candidates = dedupe_rows_by_issue(issues);
    let labels: Vec<NormalizedIssueLabel> = candidates
        .iter()
        .map(|row| {
            normalized_issue_label(
                row.get("issue_number")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
        })
        .collect();
    let eligible_indices: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(index, row)| {
            if row.get("_is_origin").and_then(Value::as_bool) == Some(true) {
                return false;
            }
            let number = row
                .get("issue_number")
                .and_then(Value::as_str)
                .unwrap_or("");
            !is_special_issue(number) && !issue_label_unidentifiable(&labels[*index])
        })
        .map(|(index, _)| index)
        .collect();
    let eligible_counts = equivalent_label_counts(
        &eligible_indices
            .iter()
            .map(|&index| labels[index].clone())
            .collect::<Vec<_>>(),
    );
    let mut label_counts: HashMap<usize, usize> = HashMap::new();
    for (position, index) in eligible_indices.iter().enumerate() {
        label_counts.insert(*index, eligible_counts[position]);
    }
    let origin_label = normalized_issue_label(origin_issue_number);

    let mut out = Vec::with_capacity(candidates.len());
    for (index, mut row) in candidates.into_iter().enumerate() {
        let number = row
            .get("issue_number")
            .and_then(Value::as_str)
            .unwrap_or("");
        let status = row.get("current_mapping_status").and_then(Value::as_str);
        let conflicting = status == Some("confirmed")
            && row.get("provider").and_then(Value::as_str) != Some(provider);
        let label = &labels[index];
        let (classification, reason): (&str, Option<String>) = if is_special_issue(number) {
            (
                "excluded_special",
                Some(format!(
                    "Issue {} is a special/annual issue and is not auto-mapped.",
                    if number.is_empty() {
                        "(unnumbered)".to_string()
                    } else {
                        number.to_string()
                    }
                )),
            )
        } else if conflicting {
            (
                "needs_review_conflict",
                Some(format!(
                    "Issue {} already has a different confirmed mapping; keeping it unchanged.",
                    number
                )),
            )
        } else if issue_label_unidentifiable(label) {
            (
                "needs_review_ambiguous",
                Some(format!(
                    "Issue label {:?} cannot be compared safely; review it manually.",
                    number
                )),
            )
        } else if status == Some("confirmed") {
            ("already_confirmed", None)
        } else if issue_labels_match(label, &origin_label) {
            if label_counts.get(&index) == Some(&1) {
                ("safe_exact_match", None)
            } else {
                (
                    "needs_review_ambiguous",
                    Some(format!(
                        "Issue {} matches more than one candidate; choose the correct mapping manually.",
                        number
                    )),
                )
            }
        } else {
            match row.get("_sibling_roster").and_then(Value::as_str) {
                Some("unique") => ("safe_exact_match", None),
                Some("duplicate") => (
                    "needs_review_ambiguous",
                    Some(format!(
                        "Issue {} matches multiple provider issues in this volume; choose one manually.",
                        number
                    )),
                ),
                _ => (
                    "unresolved",
                    Some(format!(
                        "No safe provider match for issue {} in this volume. Try a different volume/name, paste a ComicVine URL, or map this issue manually.",
                        number
                    )),
                ),
            }
        };
        let id = row
            .get("issue_id")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        let roster_only = row
            .get("_roster_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let prefix = if roster_only { "roster:" } else { "issue:" };
        let proposed = matches!(classification, "safe_exact_match" | "already_confirmed");
        if let Some(c) = counts.get(classification).and_then(Value::as_i64) {
            counts[classification] = serde_json::json!(c + 1);
        }
        if let Some(map) = row.as_object_mut() {
            map.insert(
                "row_id".to_owned(),
                serde_json::json!(format!("{prefix}{id}")),
            );
            map.insert(
                "classification".to_owned(),
                serde_json::json!(classification),
            );
            map.insert("proposed_mapping".to_owned(), serde_json::json!(proposed));
            map.insert(
                "default_selected".to_owned(),
                serde_json::json!(classification == "safe_exact_match"),
            );
            if let Some(reason) = reason {
                map.insert("reason".to_owned(), serde_json::json!(reason));
            }
        }
        out.push(row);
    }
    out
}
