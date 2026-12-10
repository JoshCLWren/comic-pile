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

async fn load_conflicts(conn: &deadpool_postgres::Object, definition_id: i32) -> Result<Vec<DefinitionConflict>, ApiError> {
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
    let Some(row) = row else { return Ok(Vec::new()); };
    let raw: String = row.get(0);
    let value: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let entries = value.get("entries").cloned().unwrap_or(Value::Null);
    let Some(items) = entries.as_array() else { return Ok(Vec::new()); };

    // Enrich migrated entries with canonical identity by resolving current confirmed mapping for issue_id.
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let position = item.get("position").and_then(Value::as_i64).unwrap_or(0) as i32;
        let issue_id = item.get("issue_id").and_then(Value::as_i64).map(|v| v as i32);
        let is_checkpoint = item.get("is_checkpoint").and_then(Value::as_bool).unwrap_or(false);
        let checkpoint_target_issue_ids = item
            .get("checkpoint_target_issue_ids")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(|v| v.as_i64().map(|n| n as i32)).collect())
            .unwrap_or_default();
        let gate = item.get("gate").and_then(Value::as_str).unwrap_or("none").to_owned();
        let external_issue_identity_id = if let Some(issue_id) = issue_id {
            let map_row = conn
                .query_opt(
                    "SELECT m.external_identity_id FROM issue_external_identity_mappings m \
                     JOIN external_identities ei ON ei.id = m.external_identity_id \
                     WHERE m.issue_id = $1 AND m.status = 'confirmed' \
                       AND ei.provider = 'comicvine' AND ei.entity_type = 'issue' \
                     ORDER BY m.id LIMIT 1",
                    &[&issue_id],
                )
                .await
                .map_err(db::query_error)?;
            map_row.map(|r| r.get::<_, i32>(0))
        } else {
            None
        };
        out.push(IdentitySequenceEntry {
            position,
            identity_key: identity_key(external_issue_identity_id, issue_id, position),
            external_issue_identity_id,
            issue_id,
            is_checkpoint,
            checkpoint_target_issue_ids,
            gate,
        });
    }
    Ok(out)
}

#[derive(Debug)]
struct SnapshotRow {
    id: i32,
    captured_at: String,
    definition_identity_sequence: Value,
    personal_state_json: Value,
}

async fn load_personal_snapshot(
    conn: &deadpool_postgres::Object,
    definition_id: i32,
    user_id: i32,
) -> Result<Option<SnapshotRow>, ApiError> {
    let row = conn
        .query_opt(
            "SELECT id, captured_at::text, definition_identity_sequence::text, personal_state_json::text \
             FROM global_cbl_personal_state_snapshots WHERE definition_id = $1 AND user_id = $2",
            &[&definition_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|r| SnapshotRow {
        id: r.get(0),
        captured_at: r.get(1),
        definition_identity_sequence: serde_json::from_str(&r.get::<_, String>(2)).unwrap_or(Value::Null),
        personal_state_json: serde_json::from_str(&r.get::<_, String>(3)).unwrap_or(Value::Null),
    }))
}

async fn load_live_personal_state(
    conn: &deadpool_postgres::Object,
    definition_id: i32,
    user_id: i32,
) -> Result<Vec<PersonalStateEntry>, ApiError> {
    // One query over definition entries; resolves the caller's mapped issue and personal state.
    let rows = conn
        .query(
            r#"
            SELECT
              ident."position",
              ident.external_issue_identity_id,
              ident.issue_id,
              ident.identity_key,
              mapped_issue.id AS mapped_issue_id,
              mapped_issue.status::text AS mapped_issue_status,
              mapped_issue.read_at::text AS mapped_issue_read_at,
              t.id AS thread_id,
              t.status::text AS thread_status,
              t.queue_position,
              t.last_rating,
              COALESCE(dep.dependency_issue_ids, '[]'::jsonb)::text AS dependency_issue_ids,
              COALESCE(dep.has_unmet_dependency, false) AS has_unmet_dependency,
              cex.id AS exclusion_id
            FROM (
              SELECT e."position", e.external_issue_identity_id, e.issue_id,
                     CASE
                       WHEN e.external_issue_identity_id IS NOT NULL THEN 'identity:' || e.external_issue_identity_id::text
                       WHEN e.issue_id IS NOT NULL THEN 'issue:' || e.issue_id::text
                       ELSE 'position:' || e."position"::text
                     END AS identity_key
              FROM global_cbl_definition_entries e
              WHERE e.definition_id = $1
            ) ident
            LEFT JOIN LATERAL (
              SELECT i.id, i.status, i.read_at, i.thread_id
              FROM issues i
              JOIN threads th ON th.id = i.thread_id
              LEFT JOIN issue_external_identity_mappings m
                ON m.issue_id = i.id AND m.status = 'confirmed'
               AND m.external_identity_id = ident.external_issue_identity_id
              WHERE th.user_id = $2
                AND (
                  (ident.external_issue_identity_id IS NOT NULL AND m.external_identity_id IS NOT NULL)
                  OR (ident.external_issue_identity_id IS NULL AND ident.issue_id IS NOT NULL AND i.id = ident.issue_id)
                )
              ORDER BY CASE WHEN ident.external_issue_identity_id IS NOT NULL THEN 0 ELSE 1 END, i.id
              LIMIT 1
            ) mapped_issue ON TRUE
            LEFT JOIN threads t ON t.id = mapped_issue.thread_id
            LEFT JOIN LATERAL (
              SELECT jsonb_agg(d.target_issue_id ORDER BY d.target_issue_id) FILTER (WHERE d.target_issue_id IS NOT NULL) AS dependency_issue_ids,
                     bool_or(dep_issue.status IS DISTINCT FROM 'read' AND dep_issue.read_at IS NULL) AS has_unmet_dependency
              FROM dependencies d
              LEFT JOIN issues dep_issue ON dep_issue.id = d.target_issue_id
              WHERE d.source_issue_id = mapped_issue.id
            ) dep ON TRUE
            LEFT JOIN LATERAL (
              SELECT ce.id
              FROM collection_exclusions ce
              WHERE ce.user_id = $2
                AND ((ce.issue_id IS NOT NULL AND ce.issue_id = mapped_issue.id)
                  OR (ce.thread_id IS NOT NULL AND ce.thread_id = mapped_issue.thread_id))
              ORDER BY ce.id LIMIT 1
            ) cex ON TRUE
            ORDER BY ident."position", ident.identity_key
            "#,
            &[&definition_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let external_issue_identity_id: Option<i32> = row.get(1);
            let mapped_issue_id: Option<i32> = row.get(4);
            let mapped_issue_status: Option<String> = row.get(5);
            let mapped_issue_read_at: Option<String> = row.get(6);
            let thread_id: Option<i32> = row.get(7);
            let thread_status: Option<String> = row.get(8);
            let queue_position: Option<i32> = row.get(9);
            let rating: Option<f64> = row.get(10);
            let dependency_issue_ids: String = row.get(11);
            let has_unmet_dependency: bool = row.get(12);
            let exclusion_id: Option<i32> = row.get(13);
            let read = mapped_issue_status.as_deref() == Some("read") || mapped_issue_read_at.is_some();
            let deps_val: Value = serde_json::from_str(&dependency_issue_ids).unwrap_or_else(|_| Value::Array(vec![]));
            let effective_eligibility = if mapped_issue_id.is_none() {
                "no_issue".to_string()
            } else if exclusion_id.is_some() {
                "excluded".to_string()
            } else if read {
                "read".to_string()
            } else if thread_status.as_deref() != Some("active") {
                "inactive_thread".to_string()
            } else if has_unmet_dependency {
                "blocked_dependency".to_string()
            } else {
                "eligible".to_string()
            };
            let queue_membership = match thread_status.as_deref() {
                None => "absent".to_string(),
                Some("active") => "active".to_string(),
                Some(other) => other.to_string(),
            };
            let queue_pos = if thread_status.as_deref() == Some("active") { queue_position } else { None };
            PersonalStateEntry {
                identity_key: row.get(3),
                external_issue_identity_id,
                mapped_issue_id,
                read_marker: serde_json::json!({
                    "read": read,
                    "read_at": mapped_issue_read_at,
                    "issue_id": mapped_issue_id,
                }),
                rating,
                queue: serde_json::json!({
                    "thread_id": thread_id,
                    "membership": queue_membership,
                    "position": queue_pos,
                }),
                dependencies: deps_val,
                exclusion: serde_json::json!({
                    "excluded": exclusion_id.is_some(),
                    "exclusion_id": exclusion_id,
                }),
                effective_eligibility,
            }
        })
        .collect())
}

fn diff_personal_state(snapshot: &[PersonalStateEntry], live: &[PersonalStateEntry]) -> Vec<PersonalStateDelta> {
    use std::collections::BTreeMap;
    let mut snap_map: BTreeMap<String, PersonalStateEntry> = BTreeMap::new();
    for e in snapshot { snap_map.insert(e.identity_key.clone(), e.clone()); }
    let mut live_map: BTreeMap<String, PersonalStateEntry> = BTreeMap::new();
    for e in live { live_map.insert(e.identity_key.clone(), e.clone()); }
    let mut keys: Vec<String> = snap_map.keys().cloned().collect();
    for k in live_map.keys() { if !snap_map.contains_key(k) { keys.push(k.clone()); } }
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
            PersonalStateDelta { identity_key: key, changed, snapshot: s, live: l }
        })
        .collect()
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
        unresolved_my_entries: detail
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
