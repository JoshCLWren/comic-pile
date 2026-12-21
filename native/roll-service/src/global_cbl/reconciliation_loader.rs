//! Reconciliation data loading functions (#6293).

use crate::global_cbl::reconciliation_helpers::*;
use crate::global_cbl::reconciliation_types::*;
use crate::{db, ApiError, AppState};
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug)]
struct SnapshotRow {
    id: i32,
    captured_at: String,
    _definition_identity_sequence: Value,
    personal_state_json: Value,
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
    Ok(rows.iter().map(conflict_from_row_pub).collect())
}

/// Parses a snapshot document that a read function rebuilt from the typed
/// tables (#7651). The function returns NULL for a snapshot with no copy, which
/// reads the same as a document that does not parse.
fn parse_rebuilt(raw: Option<String>) -> Value {
    raw.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null)
}

async fn load_migrated_sequence(
    conn: &deadpool_postgres::Object,
    definition_key: &str,
    authority_custom_cbl_list_id: Option<i32>,
) -> Result<Vec<IdentitySequenceEntry>, ApiError> {
    // Prefer the authority list's migration snapshot; fall back to any snapshot for the key.
    // The snapshot JSON is rebuilt from the typed tables (#7651).
    let row = if let Some(list_id) = authority_custom_cbl_list_id {
        conn.query_opt(
            "SELECT public.global_cbl_migration_snapshot_json(id)::text \
             FROM global_cbl_migration_snapshots WHERE custom_cbl_list_id = $1",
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
                "SELECT public.global_cbl_migration_snapshot_json(id)::text \
                 FROM global_cbl_migration_snapshots WHERE definition_key = $1 \
                 ORDER BY custom_cbl_list_id LIMIT 1",
                &[&definition_key],
            )
            .await
            .map_err(db::query_error)?,
    };
    let Some(row) = row else {
        return Ok(Vec::new());
    };
    let value = parse_rebuilt(row.get(0));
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

async fn load_personal_snapshot(
    conn: &deadpool_postgres::Object,
    definition_id: i32,
    user_id: i32,
) -> Result<Option<SnapshotRow>, ApiError> {
    let row = conn
        .query_opt(
            "SELECT id, captured_at::text, \
             public.global_cbl_identity_sequence_json(id)::text, \
             public.global_cbl_personal_state_json(id)::text \
             FROM global_cbl_personal_state_snapshots WHERE definition_id = $1 AND user_id = $2",
            &[&definition_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|r| SnapshotRow {
        id: r.get(0),
        captured_at: r.get(1),
        _definition_identity_sequence: parse_rebuilt(r.get(2)),
        personal_state_json: parse_rebuilt(r.get(3)),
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
            let read =
                mapped_issue_status.as_deref() == Some("read") || mapped_issue_read_at.is_some();
            let deps_val: Value = serde_json::from_str(&dependency_issue_ids)
                .unwrap_or_else(|_| Value::Array(vec![]));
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
            let queue_pos = if thread_status.as_deref() == Some("active") {
                queue_position
            } else {
                None
            };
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

pub async fn load_reconciliation_report(
    state: &Arc<AppState>,
    user_id: i32,
    definition_id: i32,
) -> Result<DefinitionReconciliationReport, ApiError> {
    let detail = super::domain::load_detail(state, user_id, definition_id).await?;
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
            let entries = parse_personal_state_json_pub(s.personal_state_json.clone());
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
        // Another reader's personal list id is never exposed (#7355).
        authority_custom_cbl_list_id: detail
            .summary
            .authority_custom_cbl_list_id
            .filter(|_| detail.summary.authority_user_id == user_id),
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
