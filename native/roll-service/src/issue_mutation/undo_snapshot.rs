//! Undo-evidence writer for Edit Series mutations.
//!
//! Kept beside `issue_mutation` because the write is part of that atomic edit
//! transaction; its own file keeps `issue_mutation.rs` inside its size cap.

use crate::{db, ApiError};
use serde_json::{json, Map, Value};
use tokio_postgres::Transaction;

/// Write a bounded, version-two undo delta inside the create transaction. The
/// event-keyed `POST /api/v2/undo/snapshots/{snapshot_id}/restore` deletes
/// the created issues and restores the captured pre-edit issue positions
/// and thread counters (#4026/#4027 reused by Edit Series). No separate
/// importer or new HTTP resource is introduced. Evidence is unconditional and
/// keyed by owner + the `issues_created` event, expiring after 90 days
/// (#3230): no session row is looked up, created, or required here.
pub(super) async fn insert_edit_undo_snapshot(
    tx: &Transaction<'_>,
    user_id: i32,
    event_id: i32,
    thread_id: i32,
    issue_changes: Vec<Value>,
    created_ids: &[i32],
) -> Result<i32, ApiError> {
    let thread = tx
        .query_one(
            "SELECT total_issues, next_unread_issue_id, reading_progress,
                    issues_remaining, last_rating
             FROM threads WHERE id=$1 AND user_id=$2",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut state = Map::new();
    state.insert("uses_issue_tracking".into(), json!(true));
    state.insert("issue_changes".into(), Value::Array(issue_changes));
    state.insert(
        "created_issues".into(),
        json!(created_ids
            .iter()
            .map(|id| json!({"id": id}))
            .collect::<Vec<_>>()),
    );
    state.insert(
        "total_issues".into(),
        json!(thread.get::<_, Option<i32>>(0)),
    );
    state.insert(
        "next_unread_issue_id".into(),
        json!(thread.get::<_, Option<i32>>(1)),
    );
    state.insert(
        "reading_progress".into(),
        json!(thread.get::<_, Option<String>>(2)),
    );
    state.insert("issues_remaining".into(), json!(thread.get::<_, i32>(3)));
    state.insert("last_rating".into(), json!(thread.get::<_, Option<f64>>(4)));
    let mut thread_states = Map::new();
    thread_states.insert("_version".into(), json!(2));
    thread_states.insert(thread_id.to_string(), Value::Object(state));
    let states = serde_json::to_string(&Value::Object(thread_states))
        .map_err(|error| ApiError::Internal(error.to_string()))?;
    let snapshot = tx
        .query_one(
            "INSERT INTO snapshots
                (user_id, event_id, created_at, expires_at,
                 description, snapshot_kind, schema_version)
             VALUES ($1, $2, NOW(),
                     NOW() + interval '90 days',
                     'Before Edit Series add', 'delta', 2)
             RETURNING id",
            &[&user_id, &event_id],
        )
        .await
        .map_err(db::query_error)?;
    let snapshot_id: i32 = snapshot.get(0);
    tx.execute(
        "SELECT public.snapshot_state_copy($1, $2::text::json, '{}'::text::json)",
        &[&snapshot_id, &states],
    )
    .await
    .map_err(db::query_error)?;
    crate::undo_apply::purge_expired_snapshots(tx, user_id).await?;
    Ok(snapshot_id)
}
