//! Reconciliation report for shared CBL definitions and personal state (#6293).
//!
//! Compares the migrated/rollout baseline with live definition and the caller's
//! live personal state. Personal-state deltas are computed only for the
//! authenticated caller and never expose another reader's state.

use crate::{db, ApiError, AppState};
use serde_json::Value;
use std::sync::Arc;
use tokio_postgres::Row;

use super::domain::{self, DefinitionDetailRecord, UnresolvedReferenceRecord};

#[derive(Debug, Clone, serde::Serialize)]
pub struct IdentitySequenceEntry {
    pub position: i32,
    pub identity_key: String,
    pub external_issue_identity_id: Option<i32>,
    pub issue_id: Option<i32>,
    pub is_checkpoint: bool,
    pub checkpoint_target_issue_ids: Vec<i32>,
    pub gate: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DefinitionConflict {
    pub id: i32,
    pub definition_id: i32,
    pub losing_custom_cbl_list_id: i32,
    pub winning_custom_cbl_list_id: i32,
    pub reason: String,
    pub created_at: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PersonalStateEntry {
    pub identity_key: String,
    pub external_issue_identity_id: Option<i32>,
    pub mapped_issue_id: Option<i32>,
    pub read_marker: Value,
    pub rating: Option<f64>,
    pub queue: Value,
    pub dependencies: Value,
    pub exclusion: Value,
    pub effective_eligibility: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PersonalStateDelta {
    pub identity_key: String,
    pub changed: bool,
    pub snapshot: Option<PersonalStateEntry>,
    pub live: Option<PersonalStateEntry>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PersonalStateReport {
    pub has_snapshot: bool,
    pub snapshot_id: Option<i32>,
    pub captured_at: Option<String>,
    pub difference_count: i32,
    pub deltas: Vec<PersonalStateDelta>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DefinitionReconciliationReport {
    pub definition_id: i32,
    pub definition_key: String,
    pub name: String,
    pub mode: String,
    pub authority_user_id: i32,
    pub authority_custom_cbl_list_id: Option<i32>,
    pub source_cbl_source_list_id: Option<i32>,
    pub source_revision_sha: Option<String>,
    pub source_content_hash: Option<String>,
    pub migrated_ordered_identity_sequence: Vec<IdentitySequenceEntry>,
    pub live_ordered_identity_sequence: Vec<IdentitySequenceEntry>,
    pub identity_sequence_changed: bool,
    pub conflicts: Vec<DefinitionConflict>,
    pub adoption_count: i32,
    pub unresolved_definition_entries: Vec<super::api::GlobalCblUnresolvedReference>,
    pub unresolved_my_entries: Vec<super::api::GlobalCblUnresolvedReference>,
    pub personal_state: PersonalStateReport,
}

fn identity_key(external_issue_identity_id: Option<i32>, issue_id: Option<i32>, position: i32) -> String {
    if let Some(id) = external_issue_identity_id {
        format!("identity:{id}")
    } else if let Some(id) = issue_id {
        format!("issue:{id}")
    } else {
        format!("position:{position}")
    }
}

fn sequence_from_definition(detail: &DefinitionDetailRecord) -> Vec<IdentitySequenceEntry> {
    detail
        .entries
        .iter()
        .map(|entry| IdentitySequenceEntry {
            position: entry.position,
            identity_key: identity_key(entry.external_issue_identity_id, entry.issue_id, entry.position),
            external_issue_identity_id: entry.external_issue_identity_id,
            issue_id: entry.issue_id,
            is_checkpoint: entry.is_checkpoint,
            checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids.clone(),
            gate: entry.gate.clone(),
        })
        .collect()
}

fn unresolved_dto(record: &UnresolvedReferenceRecord) -> super::api::GlobalCblUnresolvedReference {
    super::api::GlobalCblUnresolvedReference {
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

fn parse_sequence_json(value: Value) -> Vec<IdentitySequenceEntry> {
    let Some(items) = value.as_array() else { return Vec::new(); };
    items
        .iter()
        .filter_map(|item| {
            let position = item.get("position")?.as_i64()? as i32;
            let external_issue_identity_id = item
                .get("external_issue_identity_id")
                .and_then(Value::as_i64)
                .map(|v| v as i32);
            let issue_id = item.get("issue_id").and_then(Value::as_i64).map(|v| v as i32);
            let identity = item
                .get("identity_key")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| identity_key(external_issue_identity_id, issue_id, position));
            let is_checkpoint = item.get("is_checkpoint").and_then(Value::as_bool).unwrap_or(false);
            let checkpoint_target_issue_ids = item
                .get("checkpoint_target_issue_ids")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(|v| v.as_i64().map(|n| n as i32)).collect())
                .unwrap_or_default();
            let gate = item.get("gate").and_then(Value::as_str).unwrap_or("none").to_owned();
            Some(IdentitySequenceEntry {
                position,
                identity_key: identity,
                external_issue_identity_id,
                issue_id,
                is_checkpoint,
                checkpoint_target_issue_ids,
                gate,
            })
        })
        .collect()
}

fn parse_personal_state_json(value: Value) -> Vec<PersonalStateEntry> {
    let Some(items) = value.as_array() else { return Vec::new(); };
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
                mapped_issue_id: item.get("mapped_issue_id").and_then(Value::as_i64).map(|v| v as i32),
                read_marker: item.get("read_marker").cloned().unwrap_or(Value::Null),
                rating: item.get("rating").and_then(Value::as_f64),
                queue: item.get("queue").cloned().unwrap_or(Value::Null),
                dependencies: item.get("dependencies").cloned().unwrap_or_else(|| Value::Array(vec![])),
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
