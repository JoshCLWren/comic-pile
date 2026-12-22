//! #7647: typed storage for Reading List replacement snapshots.
//!
//! Reads come only from the `cbl_replacement_*` tables; every writer keeps
//! writing the legacy JSON columns too (dual write) until the #7661 drop step,
//! so rolling the app back is safe.

use super::EntryRow;
use crate::{db, ApiError};
use serde_json::{json, Value as JsonValue};

pub(super) struct StateMeta {
    pub name: String,
    pub mode: String,
    pub description: Option<String>,
    pub updated_at: Option<String>,
}

pub(super) async fn write_state(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_id: i32,
    side: &str,
    meta: &StateMeta,
    entries: &[EntryRow],
    overlaps: &JsonValue,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO cbl_replacement_states
             (snapshot_id, side, name, mode, description, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6::text::timestamptz)
         ON CONFLICT (snapshot_id, side) DO NOTHING",
        &[
            &snapshot_id,
            &side,
            &meta.name,
            &meta.mode,
            &meta.description,
            &meta.updated_at,
        ],
    )
    .await
    .map_err(db::query_error)?;

    let issue_ids: Vec<i32> = entries.iter().map(|entry| entry.issue_id).collect();
    let positions: Vec<i32> = entries.iter().map(|entry| entry.position).collect();
    let gates: Vec<String> = entries.iter().map(|entry| entry.gate.clone()).collect();
    let checkpoints: Vec<bool> = entries.iter().map(|entry| entry.is_checkpoint).collect();
    let skipped: Vec<bool> = entries.iter().map(|entry| entry.skipped).collect();
    tx.execute(
        "INSERT INTO cbl_replacement_state_entries
             (snapshot_id, side, position, issue_id, gate, is_checkpoint, skipped)
         SELECT $1, $2, entry.position, entry.issue_id, entry.gate,
                entry.is_checkpoint, entry.skipped
         FROM unnest($3::int[], $4::int[], $5::text[], $6::bool[], $7::bool[])
              AS entry(issue_id, position, gate, is_checkpoint, skipped)
         ON CONFLICT DO NOTHING",
        &[
            &snapshot_id,
            &side,
            &issue_ids,
            &positions,
            &gates,
            &checkpoints,
            &skipped,
        ],
    )
    .await
    .map_err(db::query_error)?;

    let mut target_positions: Vec<i32> = Vec::new();
    let mut target_issue_ids: Vec<i32> = Vec::new();
    for entry in entries {
        for target in &entry.checkpoint_target_issue_ids {
            target_positions.push(entry.position);
            target_issue_ids.push(*target);
        }
    }
    if !target_issue_ids.is_empty() {
        tx.execute(
            "INSERT INTO cbl_replacement_state_checkpoint_targets
                 (snapshot_id, side, entry_position, issue_id)
             SELECT $1, $2, target.entry_position, target.issue_id
             FROM unnest($3::int[], $4::int[]) AS target(entry_position, issue_id)
             ON CONFLICT DO NOTHING",
            &[&snapshot_id, &side, &target_positions, &target_issue_ids],
        )
        .await
        .map_err(db::query_error)?;
    }

    let overlaps = JsonValue::Array(overlaps.as_array().cloned().unwrap_or_default());
    tx.execute(
        "INSERT INTO cbl_replacement_state_overlap_decisions
             (snapshot_id, side, continuing_external_identity_id,
              waiting_external_identity_id)
         SELECT $1, $2, (decision.value ->> 'continuing_external_identity_id')::int,
                (decision.value ->> 'waiting_external_identity_id')::int
         FROM jsonb_array_elements($3::jsonb) AS decision(value)
         WHERE (decision.value ->> 'continuing_external_identity_id') IS NOT NULL
           AND (decision.value ->> 'waiting_external_identity_id') IS NOT NULL
           AND (decision.value ->> 'continuing_external_identity_id')::int
               <> (decision.value ->> 'waiting_external_identity_id')::int
         ON CONFLICT DO NOTHING",
        &[&snapshot_id, &side, &tokio_postgres::types::Json(&overlaps)],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(super) async fn load_state_meta(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_id: i32,
    side: &str,
) -> Result<Option<StateMeta>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT name, mode, description, updated_at::text
             FROM cbl_replacement_states
             WHERE snapshot_id = $1 AND side = $2",
            &[&snapshot_id, &side],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| StateMeta {
        name: row.get(0),
        mode: row.get(1),
        description: row.get(2),
        updated_at: row.get(3),
    }))
}

pub(super) async fn load_state_entries(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_id: i32,
    side: &str,
) -> Result<Vec<EntryRow>, ApiError> {
    let rows = tx
        .query(
            "SELECT e.issue_id, e.position, t.title, i.issue_number,
                    e.is_checkpoint,
                    COALESCE(
                        (SELECT array_agg(target.issue_id ORDER BY target.issue_id)
                         FROM cbl_replacement_state_checkpoint_targets AS target
                         WHERE target.snapshot_id = e.snapshot_id
                           AND target.side = e.side
                           AND target.entry_position = e.position),
                        '{}'::int[]),
                    e.gate, e.skipped
             FROM cbl_replacement_state_entries AS e
             JOIN issues AS i ON i.id = e.issue_id
             JOIN threads AS t ON t.id = i.thread_id
             WHERE e.snapshot_id = $1 AND e.side = $2
             ORDER BY e.position",
            &[&snapshot_id, &side],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .into_iter()
        .map(|row| EntryRow {
            issue_id: row.get(0),
            position: row.get(1),
            series_name: row.get(2),
            issue_number: row.get(3),
            is_checkpoint: row.get(4),
            checkpoint_target_issue_ids: row.get(5),
            gate: row.get(6),
            skipped: row.get(7),
        })
        .collect())
}

pub(super) async fn load_state_overlaps(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_id: i32,
    side: &str,
) -> Result<JsonValue, ApiError> {
    let rows = tx
        .query(
            "SELECT continuing_external_identity_id, waiting_external_identity_id
             FROM cbl_replacement_state_overlap_decisions
             WHERE snapshot_id = $1 AND side = $2
             ORDER BY continuing_external_identity_id, waiting_external_identity_id",
            &[&snapshot_id, &side],
        )
        .await
        .map_err(db::query_error)?;
    Ok(json!(rows
        .iter()
        .map(|row| {
            let continuing: i32 = row.get(0);
            let waiting: i32 = row.get(1);
            json!({
                "continuing_external_identity_id": continuing,
                "waiting_external_identity_id": waiting,
            })
        })
        .collect::<Vec<_>>()))
}

pub(super) async fn write_result_issues(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_id: i32,
    kind: &str,
    issue_ids: &[i32],
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO cbl_replacement_result_issues
             (snapshot_id, kind, position, issue_id)
         SELECT $1, $2, (ids.ord - 1)::int, ids.issue_id
         FROM unnest($3::int[]) WITH ORDINALITY AS ids(issue_id, ord)
         ON CONFLICT DO NOTHING",
        &[&snapshot_id, &kind, &issue_ids],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(super) async fn load_result_issues(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_id: i32,
    kind: &str,
) -> Result<Vec<i32>, ApiError> {
    let rows = tx
        .query(
            "SELECT issue_id FROM cbl_replacement_result_issues
             WHERE snapshot_id = $1 AND kind = $2
             ORDER BY position",
            &[&snapshot_id, &kind],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows.into_iter().map(|row| row.get(0)).collect())
}

pub(super) async fn write_undo_response(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_id: i32,
    updated_at: &str,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO cbl_replacement_undo_responses (snapshot_id, updated_at)
         VALUES ($1, $2::text::timestamptz)
         ON CONFLICT (snapshot_id) DO NOTHING",
        &[&snapshot_id, &updated_at],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

pub(super) async fn load_undo_response_updated_at(
    tx: &tokio_postgres::Transaction<'_>,
    snapshot_id: i32,
) -> Result<Option<String>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT updated_at::text FROM cbl_replacement_undo_responses
             WHERE snapshot_id = $1",
            &[&snapshot_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| row.get(0)))
}
