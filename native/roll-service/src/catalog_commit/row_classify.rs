//! Plan row classification, roster matching, and scope keys. Split out of
//! `catalog_commit.rs` (#7428).

use super::*;

pub(super) fn series_info_from_meta(external_id: &str, meta: &Value, external_url: Option<&str>) -> Value {
    serde_json::json!({
        "id": external_id,
        "name": meta.get("name"),
        "publisher": meta.get("publisher").and_then(|p| if p.is_object() { p.get("name").cloned() } else { Some(p.clone()) }),
        "start_year": meta.get("start_year"),
        "count_of_issues": meta.get("count_of_issues"),
        "site_detail_url": external_url,
        "image": meta.get("image"),
    })
}

// Mirror Python catalog.py's stable preview classification and dedupe rules.
// Issue-label identity is delegated to the shared matcher via
// `issue_label`; the old integer-only key dropped `1/2`/`Annual 1` rows.
pub(super) fn is_special_issue(issue_number: &str) -> bool {
    let stripped = issue_number.trim().to_lowercase();
    if stripped.is_empty() {
        return true;
    }
    if stripped.chars().all(|c| matches!(c, 'i' | 'v' | 'x')) {
        return false;
    }
    let words = [
        "annual",
        "special",
        "hc",
        "tpb",
        "gn",
        "omnibus",
        "deluxe",
        "absolute",
        "hardcover",
        "trade paperback",
        "graphic novel",
    ];
    let tokens: Vec<&str> = stripped
        .split(|c: char| !c.is_alphabetic())
        .filter(|x| !x.is_empty())
        .collect();
    if words.iter().any(|w| {
        if w.contains(' ') {
            stripped.contains(w)
        } else {
            tokens.contains(w)
        }
    }) {
        return true;
    }
    if !stripped.bytes().any(|c| c.is_ascii_digit()) {
        return true;
    }
    // Python treats a nonnumeric trailing decimal suffix as special.
    stripped
        .rsplit_once('.')
        .is_some_and(|(_, tail)| !tail.is_empty() && !tail.bytes().any(|c| c.is_ascii_digit()))
}

pub(super) fn row_precedence_key(row: &Value) -> (u8, u8, u8, String, String) {
    let status = row
        .get("current_mapping_status")
        .and_then(Value::as_str)
        .unwrap_or("");
    let rank = match status {
        "confirmed" => 0,
        "candidate" => 1,
        "unresolved" => 2,
        "rejected" => 3,
        _ => 4,
    };
    (
        u8::from(row.get("thread_id").is_none_or(Value::is_null)),
        u8::from(row.get("_sibling_roster").and_then(Value::as_str) != Some("unique")),
        rank,
        row.get("external_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        row.get("issue_number")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
    )
}

pub(super) fn dedupe_rows_by_issue(issues: &[Value]) -> Vec<Value> {
    let mut unique: HashMap<i64, Value> = HashMap::new();
    for row in issues {
        let Some(issue_id) = row.get("issue_id").and_then(Value::as_i64) else {
            continue;
        };
        unique
            .entry(issue_id)
            .and_modify(|old| {
                if row_precedence_key(row) < row_precedence_key(old) {
                    *old = row.clone();
                }
            })
            .or_insert_with(|| row.clone());
    }
    let mut rows: Vec<(i64, Value)> = unique.into_iter().collect();
    rows.sort_by_key(|(id, _)| *id);
    rows.into_iter().map(|(_, row)| row).collect()
}

pub(super) fn roster_labels(roster: &[Value]) -> Vec<NormalizedIssueLabel> {
    roster
        .iter()
        .map(|entry| {
            normalized_issue_label(
                entry
                    .get("issue_number")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
        })
        .collect()
}

pub(super) fn matching_roster<'a>(
    label: &NormalizedIssueLabel,
    roster: &'a [Value],
    roster_labels: &[NormalizedIssueLabel],
) -> Vec<&'a Value> {
    matching_label_indices(label, roster_labels)
        .into_iter()
        .map(|index| &roster[index])
        .collect()
}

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
        let classification = if is_special_issue(number) {
            "excluded_special"
        } else if conflicting {
            "needs_review_conflict"
        } else if issue_label_unidentifiable(label) {
            "needs_review_ambiguous"
        } else if status == Some("confirmed") {
            "already_confirmed"
        } else if issue_labels_match(label, &origin_label) {
            if label_counts.get(&index) == Some(&1) {
                "safe_exact_match"
            } else {
                "needs_review_ambiguous"
            }
        } else {
            match row.get("_sibling_roster").and_then(Value::as_str) {
                Some("unique") => "safe_exact_match",
                Some("duplicate") => "needs_review_ambiguous",
                _ => "unresolved",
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
        }
        out.push(row);
    }
    out
}

pub(super) fn attach_verified_roster_metadata(rows: &mut [Value], roster: &[Value]) {
    let roster_labels = roster_labels(roster);
    for row in rows {
        if row.get("thread_id").and_then(Value::as_i64).is_none() {
            continue;
        }
        let class = row.get("classification").and_then(Value::as_str);
        if !matches!(class, Some("safe_exact_match" | "already_confirmed")) {
            continue;
        }
        let already_confirmed = class == Some("already_confirmed");
        let number = row
            .get("issue_number")
            .and_then(Value::as_str)
            .unwrap_or("");
        let label = normalized_issue_label(number);
        let matches = matching_roster(&label, roster, &roster_labels);
        if matches.len() != 1
            || matches[0].get("external_id").and_then(Value::as_str)
                != row.get("external_id").and_then(Value::as_str)
        {
            continue;
        }
        let raw = matches[0].get("_provider_metadata");
        let old_title = row.get("title").cloned().unwrap_or(Value::Null);
        let title = if old_title.is_null() {
            raw.and_then(|v| v.get("name"))
                .cloned()
                .unwrap_or(Value::Null)
        } else {
            old_title
        };
        let metadata = row
            .get("_identity_metadata")
            .cloned()
            .unwrap_or(Value::Null);
        let volume_name = metadata
            .get("volume")
            .and_then(|v| v.get("name"))
            .or_else(|| metadata.get("volume_name"))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty());
        let incomplete = metadata
            .get("issue_number")
            .is_none_or(|v| v.is_null() || v.as_str().is_some_and(str::is_empty))
            || volume_name.is_none();
        if let Some(obj) = row.as_object_mut() {
            obj.insert("_roster_verified".to_owned(), serde_json::json!(true));
            obj.insert("title".to_owned(), title);
            if let Some(raw) = raw.filter(|value| value.is_object()) {
                obj.insert(
                    "_provider_metadata".to_owned(),
                    crate::comicvine_provider::normalize_roster_issue_metadata(raw),
                );
            }
            if already_confirmed && incomplete {
                obj.insert(
                    "metadata_refresh_required".to_owned(),
                    serde_json::json!(raw.is_some()),
                );
                obj.insert(
                    "default_selected".to_owned(),
                    serde_json::json!(raw.is_some()),
                );
            }
        }
    }
}

pub(super) fn derive_scope_key(rows: &[Value], origin_issue_id: i32) -> Option<String> {
    for row in rows {
        if row.get("classification").and_then(|v| v.as_str()) == Some("safe_exact_match") {
            let num = row
                .get("issue_number")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            return Some(format!("exact:{origin_issue_id}:{num}"));
        }
    }
    if rows.iter().any(|r| {
        r.get("_roster_verified")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }) {
        return Some(format!("verified:{origin_issue_id}"));
    }
    None
}
pub(super) fn derive_scope_key_str(rows: &[Value], origin_issue_id: i32) -> String {
    derive_scope_key(rows, origin_issue_id).unwrap_or_default()
}
