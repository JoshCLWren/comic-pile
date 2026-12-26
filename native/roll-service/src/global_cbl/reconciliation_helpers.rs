//! Reconciliation helper functions (#6293).

use crate::global_cbl::api::GlobalCblUnresolvedReference;
use crate::global_cbl::domain::{DefinitionDetailRecord, UnresolvedReferenceRecord};
use crate::global_cbl::reconciliation_types::*;
use serde_json::Value;
use std::collections::BTreeMap;
use tokio_postgres::Row;

pub(crate) fn identity_key(
    external_issue_identity_id: Option<i32>,
    issue_id: Option<i32>,
    position: i32,
) -> String {
    if let Some(id) = external_issue_identity_id {
        format!("identity:{id}")
    } else if let Some(id) = issue_id {
        format!("issue:{id}")
    } else {
        format!("position:{position}")
    }
}

pub(crate) fn sequence_from_definition(
    detail: &DefinitionDetailRecord,
) -> Vec<IdentitySequenceEntry> {
    detail
        .entries
        .iter()
        .map(|entry| IdentitySequenceEntry {
            position: entry.position,
            identity_key: identity_key(
                entry.external_issue_identity_id,
                entry.issue_id,
                entry.position,
            ),
            external_issue_identity_id: entry.external_issue_identity_id,
            issue_id: entry.issue_id,
            is_checkpoint: entry.is_checkpoint,
            checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids.clone(),
            gate: entry.gate.clone(),
        })
        .collect()
}

pub(crate) fn unresolved_dto(record: &UnresolvedReferenceRecord) -> GlobalCblUnresolvedReference {
    GlobalCblUnresolvedReference {
        id: record.id,
        definition_id: record.definition_id,
        custom_cbl_list_id: record.custom_cbl_list_id,
        position: record.position,
        external_issue_identity_id: record.external_issue_identity_id,
        external_series_identity_id: record.external_series_identity_id,
        series_name: record.series_name.clone(),
        issue_number: record.issue_number.clone(),
        volume_year: record.volume_year,
        publication_year: record.publication_year,
        evidence: record.evidence_json.clone(),
    }
}

fn conflict_from_row(row: &Row) -> DefinitionConflict {
    DefinitionConflict {
        id: row.get(0),
        definition_id: row.get(1),
        losing_custom_cbl_list_id: row.get(2),
        winning_custom_cbl_list_id: row.get(3),
        reason: row.get(4),
        created_at: row.get(5),
    }
}

fn parse_personal_state_json(value: Value) -> Vec<PersonalStateEntry> {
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

pub(crate) fn conflict_from_row_pub(row: &Row) -> DefinitionConflict {
    conflict_from_row(row)
}

pub(crate) fn parse_personal_state_json_pub(value: Value) -> Vec<PersonalStateEntry> {
    parse_personal_state_json(value)
}
