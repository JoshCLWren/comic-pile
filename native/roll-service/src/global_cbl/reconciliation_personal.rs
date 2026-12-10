//! Per-reader personal-state snapshot capture and live-state comparison (#6293).
//!
//! Compares the immutable rollout snapshot captured per reader with live
//! state, per issue identity, for read markers, ratings, queue membership and
//! position, dependencies, exclusions, and effective eligibility. Never
//! exposes another reader's state: every query is scoped to the caller.

use serde_json::Value;

use crate::{db, ApiError};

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

#[derive(Debug)]
pub(crate) struct SnapshotRow {
    pub(crate) id: i32,
    pub(crate) captured_at: String,
    pub(crate) _definition_identity_sequence: Value,
    pub(crate) personal_state_json: Value,
}

pub(crate) async fn load_personal_snapshot(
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
        _definition_identity_sequence: serde_json::from_str(&r.get::<_, String>(2))
            .unwrap_or(Value::Null),
        personal_state_json: serde_json::from_str(&r.get::<_, String>(3)).unwrap_or(Value::Null),
    }))
}

pub(crate) async fn load_live_personal_state(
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

pub(crate) fn diff_personal_state(
    snapshot: &[PersonalStateEntry],
    live: &[PersonalStateEntry],
) -> Vec<PersonalStateDelta> {
    use std::collections::BTreeMap;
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

