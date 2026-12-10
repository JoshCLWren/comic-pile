//! Diff and parsing logic for personal state reconciliation.

use crate::global_cbl::reconciliation::types::{PersonalStateEntry, PersonalStateDelta};
use serde_json::Value;
use std::collections::BTreeMap;

/// Parse personal state JSON from the snapshot into structured entries.
pub(crate) fn parse_personal_state_json(value: Value) -> Vec<PersonalStateEntry> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let identity_key = item.get("identity_key")?.as_str()?.to_owned();
            Some(PersonalStateEntry {
                identity_key,
                external_issue_identity_id: item
                    .get("external_issue_identity_id")
                    .and_then(Value::as_i64)
                    .map(|v| v as i32),
                mapped_issue_id: item
                    .get("mapped_issue_id")
                    .and_then(Value::as_i64)
                    .map(|v| v as i32),
                read_marker: item.get("read_marker").cloned().unwrap_or(Value::Null),
                rating: item.get("rating").and_then(Value::as_f64),
                queue: item.get("queue").cloned().unwrap_or(Value::Null),
                dependencies: item
                    .get("dependencies")
                    .cloned()
                    .unwrap_or_else(|| Value::Array(vec![])),
                exclusion: item.get("exclusion").cloned().unwrap_or(Value::Null),
                effective_eligibility: item
                    .get("effective_eligibility")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_owned(),
            })
        })
        .collect()
}

/// Compare two personal state entries for equality.
fn personal_entry_eq(a: &PersonalStateEntry, b: &PersonalStateEntry) -> bool {
    a.identity_key == b.identity_key
        && a.external_issue_identity_id == b.external_issue_identity_id
        && a.mapped_issue_id == b.mapped_issue_id
        && a.read_marker == b.read_marker
        && a.rating == b.rating
        && a.queue == b.queue
        && a.dependencies == b.dependencies
        && a.exclusion == b.exclusion
        && a.effective_eligibility == b.effective_eligibility
}

/// Compute deltas between snapshot and live personal state by identity key.
pub(crate) fn diff_personal_state(
    snapshot: &[PersonalStateEntry],
    live: &[PersonalStateEntry],
) -> Vec<PersonalStateDelta> {
    let mut snap_map: BTreeMap<String, PersonalStateEntry> = BTreeMap::new();
    for e in snapshot {
        snap_map.insert(e.identity_key.clone(), e.clone());
    }
    let mut live_map: BTreeMap<String, PersonalStateEntry> = BTreeMap::new();
    for e in live {
        live_map.insert(e.identity_key.clone(), e.clone());
    }
    let mut keys: Vec<String> = snap_map.keys().cloned().collect();
    for k in live_map.keys() {
        if !snap_map.contains_key(k) {
            keys.push(k.clone());
        }
    }
    keys.sort();
    keys.into_iter()
        .map(|key| {
            let s = snap_map.get(&key).cloned();
            let l = live_map.get(&key).cloned();
            let changed = match (&s, &l) {
                (Some(a), Some(b)) => !personal_entry_eq(a, b),
                (None, None) => false,
                _ => true,
            };
            PersonalStateDelta {
                identity_key: key,
                changed,
                snapshot: s,
                live: l,
            }
        })
        .collect()
}
