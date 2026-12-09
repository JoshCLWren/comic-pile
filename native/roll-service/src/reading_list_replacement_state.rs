//! Replacement snapshot state helpers (#6290): entry rows, snapshot
//! JSON shape (including the linked shared-definition id), and the
//! set-based membership/overlap writes shared by commit and Undo in
//! `reading_list_replacement`.

use crate::{
    db,
    reading_list_replacement::{structured, ReplacementEntryIntent, ReplacementEntryView},
    ApiError,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone)]
pub(crate) struct EntryRow {
    pub(crate) issue_id: i32,
    pub(crate) position: i32,
    pub(crate) series_name: String,
    pub(crate) issue_number: String,
    pub(crate) is_checkpoint: bool,
    pub(crate) checkpoint_target_issue_ids: Vec<i32>,
    pub(crate) gate: String,
    pub(crate) skipped: bool,
}

impl EntryRow {
    pub(crate) fn view(&self, saved: bool, manual: bool) -> ReplacementEntryView {
        ReplacementEntryView {
            issue_id: self.issue_id,
            position: self.position,
            series_name: self.series_name.clone(),
            issue_number: self.issue_number.clone(),
            is_checkpoint: self.is_checkpoint,
            checkpoint_target_issue_ids: self.checkpoint_target_issue_ids.clone(),
            gate: self.gate.clone(),
            skipped: self.skipped,
            saved,
            manual,
        }
    }
}

pub(crate) async fn load_entries(
    tx: &tokio_postgres::Transaction<'_>,
    list_id: i32,
) -> Result<Vec<EntryRow>, ApiError> {
    let rows = tx
        .query(
            "SELECT e.issue_id, e.position, t.title, i.issue_number,
                    e.is_checkpoint, e.checkpoint_target_issue_ids::text,
                    e.gate, e.skipped
             FROM custom_cbl_entries e
             JOIN issues i ON i.id = e.issue_id
             JOIN threads t ON t.id = i.thread_id
             WHERE e.list_id = $1
             ORDER BY e.position, e.id",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    rows.into_iter()
        .map(|row| {
            let targets: Vec<i32> =
                serde_json::from_str(&row.get::<_, String>(5)).unwrap_or_default();
            Ok(EntryRow {
                issue_id: row.get(0),
                position: row.get(1),
                series_name: row.get(2),
                issue_number: row.get(3),
                is_checkpoint: row.get(4),
                checkpoint_target_issue_ids: targets,
                gate: row.get(6),
                skipped: row.get(7),
            })
        })
        .collect()
}

pub(crate) async fn load_overlap_decisions(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<JsonValue, ApiError> {
    let rows = tx
        .query(
            "SELECT continuing_external_identity_id, waiting_external_identity_id
             FROM custom_cbl_overlap_decisions
             WHERE user_id = $1 AND list_id = $2
             ORDER BY id",
            &[&user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(json!(rows
        .iter()
        .map(|row| {
            json!({
                "continuing_external_identity_id": row.get::<_, i32>(0),
                "waiting_external_identity_id": row.get::<_, i32>(1),
            })
        })
        .collect::<Vec<_>>()))
}

pub(crate) fn intent_json(
    old: &[EntryRow],
    requested: &Option<BTreeMap<i32, ReplacementEntryIntent>>,
) -> JsonValue {
    let mut map = serde_json::Map::new();
    for entry in old {
        map.insert(
            entry.issue_id.to_string(),
            json!({
                "is_checkpoint": entry.is_checkpoint,
                "checkpoint_target_issue_ids": entry.checkpoint_target_issue_ids,
                "gate": entry.gate,
                "skipped": entry.skipped,
            }),
        );
    }
    if let Some(intents) = requested {
        for (issue_id, intent) in intents {
            map.insert(
                issue_id.to_string(),
                json!({
                    "is_checkpoint": intent.is_checkpoint,
                    "checkpoint_target_issue_ids": intent.checkpoint_target_issue_ids,
                    "gate": intent.gate,
                    "skipped": intent.skipped,
                }),
            );
        }
    }
    JsonValue::Object(map)
}

pub(crate) fn state_json(
    name: &str,
    description: Option<&str>,
    mode: &str,
    entries: &[EntryRow],
    overlaps: &JsonValue,
    global_definition_id: Option<i32>,
) -> JsonValue {
    json!({
        "name": name,
        "description": description,
        "mode": mode,
        // #6290: the shared definition this participation was linked to
        // in this state, so Undo can restore the exact prior link (or
        // its absence) instead of leaving the replacement's source
        // definition attached. Legacy snapshots lack the key; Undo then
        // leaves the current link untouched.
        "global_definition_id": global_definition_id,
        "entries": entries.iter().map(|entry| {
            json!({
                "issue_id": entry.issue_id,
                "position": entry.position,
                "series_name": entry.series_name,
                "issue_number": entry.issue_number,
                "is_checkpoint": entry.is_checkpoint,
                "checkpoint_target_issue_ids": entry.checkpoint_target_issue_ids,
                "gate": entry.gate,
                "skipped": entry.skipped,
            })
        }).collect::<Vec<_>>(),
        "overlap_decisions": overlaps,
    })
}

pub(crate) fn entries_from_state(state: &JsonValue) -> Result<Vec<EntryRow>, ApiError> {
    let entries = state
        .get("entries")
        .and_then(|value| value.as_array())
        .ok_or_else(|| {
            structured(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "replacement_snapshot_invalid",
                "Replacement snapshot has no entries",
            )
        })?;
    entries
        .iter()
        .map(|entry| {
            let targets = entry
                .get("checkpoint_target_issue_ids")
                .and_then(|value| value.as_array())
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|value| value.as_i64().map(|id| id as i32))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            Ok(EntryRow {
                issue_id: entry
                    .get("issue_id")
                    .and_then(|value| value.as_i64())
                    .ok_or_else(|| {
                        structured(
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            "replacement_snapshot_invalid",
                            "Replacement snapshot entry has no issue_id",
                        )
                    })? as i32,
                position: entry
                    .get("position")
                    .and_then(|value| value.as_i64())
                    .unwrap_or(0) as i32,
                series_name: entry
                    .get("series_name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string(),
                issue_number: entry
                    .get("issue_number")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string(),
                is_checkpoint: entry
                    .get("is_checkpoint")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
                checkpoint_target_issue_ids: targets,
                gate: entry
                    .get("gate")
                    .and_then(|value| value.as_str())
                    .unwrap_or("none")
                    .to_string(),
                skipped: entry
                    .get("skipped")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
            })
        })
        .collect()
}

/// Set-based membership write. Intents for retained entries are merged in SQL
/// from a single JSONB parameter; no per-issue round trip is issued.
pub(crate) async fn write_entries(
    tx: &tokio_postgres::Transaction<'_>,
    list_id: i32,
    ids: &[i32],
    intents: &JsonValue,
) -> Result<(), ApiError> {
    // Rebuild the whole ordered membership in one statement pair. A partial
    // delete would leave retained entries at their old positions and collide
    // with the unique (list_id, position) constraint when the reviewed order
    // changes; intents for retained issues are carried in `intents`.
    tx.execute(
        "DELETE FROM custom_cbl_entries WHERE list_id = $1",
        &[&list_id],
    )
    .await
    .map_err(db::query_error)?;
    if ids.is_empty() {
        return Ok(());
    }
    tx.execute(
        r#"
        INSERT INTO custom_cbl_entries
          (list_id, issue_id, position, created_at, is_checkpoint,
           checkpoint_target_issue_ids, gate, skipped)
        SELECT $1, ids.issue_id, (ids.ord - 1)::int, NOW(),
               COALESCE((intent ->> 'is_checkpoint')::bool, false),
               COALESCE(intent -> 'checkpoint_target_issue_ids', '[]'::jsonb)::json,
               COALESCE(intent ->> 'gate', 'none'),
               COALESCE((intent ->> 'skipped')::bool, false)
        FROM unnest($2::int[]) WITH ORDINALITY AS ids(issue_id, ord)
        CROSS JOIN LATERAL (SELECT $3::jsonb -> ids.issue_id::text AS intent) AS chosen
        ON CONFLICT (list_id, issue_id) DO UPDATE SET
          position = EXCLUDED.position,
          is_checkpoint = EXCLUDED.is_checkpoint,
          checkpoint_target_issue_ids = EXCLUDED.checkpoint_target_issue_ids,
          gate = EXCLUDED.gate,
          skipped = EXCLUDED.skipped
        "#,
        &[&list_id, &ids, &tokio_postgres::types::Json(intents)],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(crate) async fn write_overlap_decisions(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
    decisions: &JsonValue,
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM custom_cbl_overlap_decisions WHERE user_id = $1 AND list_id = $2",
        &[&user_id, &list_id],
    )
    .await
    .map_err(db::query_error)?;
    let items = decisions.as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        return Ok(());
    }
    tx.execute(
        r#"
        INSERT INTO custom_cbl_overlap_decisions
          (user_id, list_id, continuing_external_identity_id,
           waiting_external_identity_id, created_at, updated_at)
        SELECT $1, $2, (d ->> 'continuing_external_identity_id')::int,
               (d ->> 'waiting_external_identity_id')::int, NOW(), NOW()
        FROM jsonb_array_elements($3::jsonb) AS d
        WHERE (d ->> 'continuing_external_identity_id') IS NOT NULL
          AND (d ->> 'waiting_external_identity_id') IS NOT NULL
          AND (d ->> 'continuing_external_identity_id')::int
              <> (d ->> 'waiting_external_identity_id')::int
        "#,
        &[&user_id, &list_id, &tokio_postgres::types::Json(decisions)],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(crate) fn project_after(
    source_ids: &[i32],
    old: &[EntryRow],
    kept_manual: &[i32],
    requested_intents: &Option<BTreeMap<i32, ReplacementEntryIntent>>,
    series_names: &HashMap<i32, (String, String)>,
) -> Vec<EntryRow> {
    let mut ordered = source_ids.to_vec();
    for id in kept_manual {
        if !ordered.contains(id) {
            ordered.push(*id);
        }
    }
    let old_by_id: BTreeMap<i32, &EntryRow> =
        old.iter().map(|entry| (entry.issue_id, entry)).collect();
    ordered
        .into_iter()
        .enumerate()
        .map(|(index, issue_id)| {
            let old_entry = old_by_id.get(&issue_id).copied();
            let intent = requested_intents
                .as_ref()
                .and_then(|intents| intents.get(&issue_id));
            let (series_name, issue_number) = series_names
                .get(&issue_id)
                .cloned()
                .or_else(|| {
                    old_entry.map(|entry| (entry.series_name.clone(), entry.issue_number.clone()))
                })
                .unwrap_or_else(|| (format!("Issue {issue_id}"), String::new()));
            EntryRow {
                issue_id,
                position: index as i32,
                series_name,
                issue_number,
                is_checkpoint: intent
                    .map(|value| value.is_checkpoint)
                    .or_else(|| old_entry.map(|entry| entry.is_checkpoint))
                    .unwrap_or(false),
                checkpoint_target_issue_ids: intent
                    .map(|value| value.checkpoint_target_issue_ids.clone())
                    .or_else(|| old_entry.map(|entry| entry.checkpoint_target_issue_ids.clone()))
                    .unwrap_or_default(),
                gate: intent
                    .map(|value| value.gate.clone())
                    .or_else(|| old_entry.map(|entry| entry.gate.clone()))
                    .unwrap_or_else(default_gate),
                skipped: intent
                    .map(|value| value.skipped)
                    .or_else(|| old_entry.map(|entry| entry.skipped))
                    .unwrap_or(false),
            }
        })
        .collect()
}
