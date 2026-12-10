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
    pub unresolved_adopter_entries: Vec<super::api::GlobalCblUnresolvedReference>,
    pub personal_state: PersonalStateReport,
}

fn identity_key(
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

fn sequence_from_definition(detail: &DefinitionDetailRecord) -> Vec<IdentitySequenceEntry> {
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


async fn load_conflicts(
    conn: &deadpool_postgres::Object,
    definition_id: i32,
) -> Result<Vec<DefinitionConflict>, ApiError> {
    let rows = conn
        .query(
            "SELECT id, definition_id, losing_custom_cbl_list_id, winning_custom_cbl_list_id, reason, created_at::text \
             FROM global_cbl_definition_conflicts WHERE definition_id = $1 ORDER BY losing_custom_cbl_list_id, id",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows.iter().map(conflict_from_row).collect())
}

async fn load_migrated_sequence(
    conn: &deadpool_postgres::Object,
    definition_key: &str,
    authority_custom_cbl_list_id: Option<i32>,
) -> Result<Vec<IdentitySequenceEntry>, ApiError> {
    // Prefer the authority list's migration snapshot; fall back to any snapshot for the key.
    let row = if let Some(list_id) = authority_custom_cbl_list_id {
        conn.query_opt(
            "SELECT snapshot_json::text FROM global_cbl_migration_snapshots WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?
    } else {
        None
    };
    let row = match row {
        Some(r) => Some(r),
        None => conn
            .query_opt(
                "SELECT snapshot_json::text FROM global_cbl_migration_snapshots WHERE definition_key = $1 ORDER BY custom_cbl_list_id LIMIT 1",
                &[&definition_key],
            )
            .await
            .map_err(db::query_error)?,
    };
    let Some(row) = row else {
        return Ok(Vec::new());
    };
    let raw: String = row.get(0);
    let value: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let entries = value.get("entries").cloned().unwrap_or(Value::Null);
    let Some(items) = entries.as_array() else {
        return Ok(Vec::new());
    };

    // Enrich migrated entries with canonical identity by resolving current confirmed mapping for issue_id.
    struct MigratedEntry {
        position: i32,
        issue_id: Option<i32>,
        is_checkpoint: bool,
        checkpoint_target_issue_ids: Vec<i32>,
        gate: String,
    }
    let mut parsed: Vec<MigratedEntry> = Vec::with_capacity(items.len());
    let mut issue_ids: Vec<i32> = Vec::new();
    for item in items {
        let position = item.get("position").and_then(Value::as_i64).unwrap_or(0) as i32;
        let issue_id = item
            .get("issue_id")
            .and_then(Value::as_i64)
            .map(|v| v as i32);
        let is_checkpoint = item
            .get("is_checkpoint")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let checkpoint_target_issue_ids = item
            .get("checkpoint_target_issue_ids")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_i64().map(|n| n as i32))
                    .collect()
            })
            .unwrap_or_default();
        let gate = item
            .get("gate")
            .and_then(Value::as_str)
            .unwrap_or("none")
            .to_owned();
        if let Some(id) = issue_id {
            if !issue_ids.contains(&id) {
                issue_ids.push(id);
            }
        }
        parsed.push(MigratedEntry {
            position,
            issue_id,
            is_checkpoint,
            checkpoint_target_issue_ids,
            gate,
        });
    }
    let map_rows = conn
        .query(
            "SELECT DISTINCT ON (m.issue_id) m.issue_id, m.external_identity_id \
             FROM issue_external_identity_mappings m \
             JOIN external_identities ei ON ei.id = m.external_identity_id \
             WHERE m.issue_id = ANY($1) AND m.status = 'confirmed' \
               AND ei.provider = 'comicvine' AND ei.entity_type = 'issue' \
             ORDER BY m.issue_id, m.id",
            &[&issue_ids],
        )
        .await
        .map_err(db::query_error)?;
    let mut by_issue: std::collections::BTreeMap<i32, i32> = std::collections::BTreeMap::new();
    for row in map_rows {
        by_issue.insert(row.get(0), row.get(1));
    }
    let mut out = Vec::with_capacity(parsed.len());
    for entry in parsed {
        let external_issue_identity_id = entry.issue_id.and_then(|id| by_issue.get(&id).copied());
        out.push(IdentitySequenceEntry {
            position: entry.position,
            identity_key: identity_key(external_issue_identity_id, entry.issue_id, entry.position),
            external_issue_identity_id,
            issue_id: entry.issue_id,
            is_checkpoint: entry.is_checkpoint,
            checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids,
            gate: entry.gate,
        });
    }
    Ok(out)
}


pub(crate) async fn load_reconciliation_report(
    state: &Arc<AppState>,
    user_id: i32,
    definition_id: i32,
) -> Result<DefinitionReconciliationReport, ApiError> {
    let detail = domain::load_detail(state, user_id, definition_id).await?;
    let conn = db::checkout(state).await?;
    let conflicts = load_conflicts(&conn, definition_id).await?;
    let migrated = load_migrated_sequence(
        &conn,
        &detail.summary.definition_key,
        detail.summary.authority_custom_cbl_list_id,
    )
    .await?;
    let live = sequence_from_definition(&detail);
    let migrated_keys: Vec<String> = migrated.iter().map(|e| e.identity_key.clone()).collect();
    let live_keys: Vec<String> = live.iter().map(|e| e.identity_key.clone()).collect();
    let identity_sequence_changed = migrated_keys != live_keys;

    let snapshot = load_personal_snapshot(&conn, definition_id, user_id).await?;
    let live_personal = load_live_personal_state(&conn, definition_id, user_id).await?;
    let (has_snapshot, snapshot_id, captured_at, snap_entries) = match snapshot {
        Some(s) => {
            let entries = parse_personal_state_json(s.personal_state_json.clone());
            (true, Some(s.id), Some(s.captured_at.clone()), entries)
        }
        None => (false, None, None, Vec::new()),
    };
    let deltas = if has_snapshot {
        diff_personal_state(&snap_entries, &live_personal)
    } else {
        // No snapshot: report live state with no baseline differences.
        live_personal
            .iter()
            .map(|e| PersonalStateDelta {
                identity_key: e.identity_key.clone(),
                changed: false,
                snapshot: None,
                live: Some(e.clone()),
            })
            .collect()
    };
    let difference_count = deltas.iter().filter(|d| d.changed).count() as i32;

    Ok(DefinitionReconciliationReport {
        definition_id: detail.summary.id,
        definition_key: detail.summary.definition_key.clone(),
        name: detail.summary.name.clone(),
        mode: detail.summary.mode.clone(),
        authority_user_id: detail.summary.authority_user_id,
        authority_custom_cbl_list_id: detail.summary.authority_custom_cbl_list_id,
        source_cbl_source_list_id: detail.summary.source_cbl_source_list_id,
        source_revision_sha: detail.summary.source_revision_sha.clone(),
        source_content_hash: detail.summary.source_content_hash.clone(),
        migrated_ordered_identity_sequence: migrated,
        live_ordered_identity_sequence: live,
        identity_sequence_changed,
        conflicts,
        adoption_count: detail.summary.adopter_count,
        unresolved_definition_entries: detail
            .unresolved_references
            .iter()
            .map(unresolved_dto)
            .collect(),
        unresolved_adopter_entries: detail
            .my_unresolved_references
            .iter()
            .map(unresolved_dto)
            .collect(),
        personal_state: PersonalStateReport {
            has_snapshot,
            snapshot_id,
            captured_at,
            difference_count,
            deltas,
        },
    })
}
