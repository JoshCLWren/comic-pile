//! Trusted authored edits and propagation for global CBL definitions (#6288).
//!
//! Lock order is deadlock-free across adopt/edit/remove: definition row
//! first, then per-reader advisory locks in ascending user order, then that
//! reader's participation rows.

use crate::{
    auth::AuthenticatedUser,
    db,
    global_cbl::{
        domain::{
            load_snapshot, not_found, validate_entry_writes, AuthoredEntryWrite, EditOutcome,
        },
        participation,
    },
    reading_list::{validate_mode, validate_name},
    ApiError, AppState,
};
use serde_json::json;
use std::sync::Arc;
use tokio_postgres::Transaction;

/// Entry references must exist; an `issue_id` reference must belong to the
/// editing authority (another reader's issue must never become a definition
/// reference). One set-based probe per reference kind.
pub(crate) async fn validate_entry_references(
    tx: &Transaction<'_>,
    editor_user_id: i32,
    entries: &[AuthoredEntryWrite],
) -> Result<(), ApiError> {
    let external_ids: Vec<i32> = entries
        .iter()
        .filter_map(|entry| entry.external_issue_identity_id)
        .collect();
    if !external_ids.is_empty() {
        let found = tx
            .query_one(
                "SELECT count(*)::int FROM external_identities WHERE id = ANY($1::int[])",
                &[&external_ids],
            )
            .await
            .map_err(db::query_error)?;
        let found: i32 = found.get(0);
        if found != external_ids.len() as i32 {
            return Err(ApiError::BadRequest(
                "entries reference an unknown external_issue_identity_id".to_string(),
            ));
        }
    }
    let issue_ids: Vec<i32> = entries.iter().filter_map(|entry| entry.issue_id).collect();
    if !issue_ids.is_empty() {
        let found = tx
            .query_one(
                "SELECT count(*)::int FROM issues i \
                 JOIN threads t ON t.id = i.thread_id AND t.user_id = $2 \
                 WHERE i.id = ANY($1::int[])",
                &[&issue_ids, &editor_user_id],
            )
            .await
            .map_err(db::query_error)?;
        let found: i32 = found.get(0);
        if found != issue_ids.len() as i32 {
            return Err(ApiError::BadRequest(
                "entries reference an issue that does not belong to the definition authority"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

/// Replace the authored entry sequence with one set-based insert.
pub(crate) async fn replace_definition_entries(
    tx: &Transaction<'_>,
    definition_id: i32,
    entries: &[AuthoredEntryWrite],
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM global_cbl_definition_entries WHERE definition_id = $1",
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;
    let positions: Vec<i32> = (0..entries.len() as i32).collect();
    let externals: Vec<i32> = entries
        .iter()
        .map(|entry| entry.external_issue_identity_id.unwrap_or(0))
        .collect();
    let issue_ids: Vec<i32> = entries
        .iter()
        .map(|entry| entry.issue_id.unwrap_or(0))
        .collect();
    let checkpoints: Vec<bool> = entries.iter().map(|entry| entry.is_checkpoint).collect();
    let targets: Vec<String> = entries
        .iter()
        .map(|entry| {
            serde_json::to_string(&entry.checkpoint_target_issue_ids)
                .unwrap_or_else(|_| "[]".to_string())
        })
        .collect();
    let gates: Vec<String> = entries.iter().map(|entry| entry.gate.clone()).collect();
    tx.execute(
        r#"INSERT INTO global_cbl_definition_entries
             (definition_id, "position", issue_id, external_issue_identity_id,
              is_checkpoint, checkpoint_target_issue_ids, gate, created_at)
           SELECT $1, pos, NULLIF(issue_id, 0), NULLIF(external, 0), is_cp,
                  targets::json, gate::varchar(14), NOW()
           FROM unnest($2::int[], $3::int[], $4::int[], $5::bool[], $6::text[], $7::text[])
             AS e(pos, issue_id, external, is_cp, targets, gate)"#,
        &[
            &definition_id,
            &positions,
            &issue_ids,
            &externals,
            &checkpoints,
            &targets,
            &gates,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// One trusted authored edit, already validated at the transport layer.
pub(crate) struct DefinitionEdit {
    pub expected_revision: String,
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub mode: Option<String>,
    pub entries: Option<Vec<AuthoredEntryWrite>>,
    /// Personal skipped flags for the caller's own participation only.
    pub caller_skipped_intents: Option<std::collections::BTreeMap<i32, bool>>,
}

/// Core edit logic that runs inside an existing transaction.
/// Used by callers that need atomicity with prior writes in the same transaction.
pub(crate) async fn edit_definition_tx(
    tx: &Transaction<'_>,
    editor: AuthenticatedUser,
    definition_id: i32,
    edit: DefinitionEdit,
) -> Result<EditOutcome, ApiError> {
    let DefinitionEdit {
        expected_revision,
        name,
        description,
        mode,
        entries,
        caller_skipped_intents,
    } = edit;
    let new_name = name.as_deref().map(validate_name).transpose()?;
    let new_mode = mode
        .as_deref()
        .map(|value| validate_mode(Some(value)))
        .transpose()?;
    if let Some(some_entries) = entries.as_deref() {
        validate_entry_writes(some_entries)?;
    }

    // Lock order (deadlock-free across adopt/edit/remove): definition row,
    // then per-reader advisory locks in ascending user order, then that
    // reader's participation rows.
    let (snapshot, current_revision) = load_snapshot(tx, definition_id, true)
        .await?
        .ok_or_else(not_found)?;
    if snapshot.authority_user_id != editor.id() {
        return Err(ApiError::Forbidden(
            "Only the definition authority may edit this definition".to_string(),
        ));
    }
    if current_revision != expected_revision.trim() {
        return Err(ApiError::structured(
            axum::http::StatusCode::CONFLICT,
            json!({
                "code": "global_cbl_definition_revision_conflict",
                "message": "The definition changed since it was read; reload it before editing",
                "definition_id": definition_id,
                "current_revision": current_revision,
            }),
        ));
    }
    if let Some(some_entries) = entries.as_deref() {
        validate_entry_references(tx, editor.id(), some_entries).await?;
    }

    let final_name = new_name.unwrap_or_else(|| snapshot.name.clone());
    let final_description = match &description {
        Some(Some(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(None) => None,
        None => snapshot.description.clone(),
    };
    let final_mode = new_mode.unwrap_or_else(|| snapshot.mode.clone());
    tx.execute(
        "UPDATE global_cbl_definitions \
         SET name = $2, description = $3, mode = $4, updated_at = clock_timestamp() \
         WHERE id = $1",
        &[&definition_id, &final_name, &final_description, &final_mode],
    )
    .await
    .map_err(db::query_error)?;

    if let Some(some_entries) = entries.as_deref() {
        replace_definition_entries(tx, definition_id, some_entries).await?;
    }
    let (updated_snapshot, _) = load_snapshot(tx, definition_id, false)
        .await?
        .ok_or_else(not_found)?;

    // Adopters in deterministic order; advisory lock precedes each reader's
    // row locks, matching the canonical Reading List writer order.
    let adopters = tx
        .query(
            "SELECT id, user_id, custom_cbl_list_id \
             FROM global_cbl_definition_adoptions \
             WHERE definition_id = $1 ORDER BY user_id, id",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut propagated: i32 = 0;
    for adopter in &adopters {
        let adoption_id: i32 = adopter.get(0);
        let adopter_user_id: i32 = adopter.get(1);
        let list_id: i32 = adopter.get(2);
        participation::lock_reader(tx, adopter_user_id).await?;
        let still_adopted = tx
            .query_opt(
                "SELECT id FROM global_cbl_definition_adoptions \
                 WHERE id = $1 AND definition_id = $2 FOR UPDATE",
                &[&adoption_id, &definition_id],
            )
            .await
            .map_err(db::query_error)?;
        if still_adopted.is_none() {
            continue;
        }
        let list_row = tx
            .query_opt(
                "SELECT id FROM custom_cbl_lists WHERE id = $1 AND user_id = $2 FOR UPDATE",
                &[&list_id, &adopter_user_id],
            )
            .await
            .map_err(db::query_error)?;
        if list_row.is_none() {
            continue;
        }
        participation::rebuild_participation(tx, adopter_user_id, list_id, &updated_snapshot)
            .await?;

        // Apply the caller's personal skipped flags after rebuild, if this is
        // the editor and they provided skipped intents.
        if adopter_user_id == editor.id() {
            if let Some(intents) = &caller_skipped_intents {
                if !intents.is_empty() {
                    let issue_ids: Vec<i32> = intents.keys().copied().collect();
                    let skipped_values: Vec<bool> = intents.values().copied().collect();
                    tx.execute(
                        r#"UPDATE custom_cbl_entries SET skipped = v.skipped
                           FROM (SELECT UNNEST($2::int[]) AS issue_id, UNNEST($3::bool[]) AS skipped) AS v
                           WHERE custom_cbl_entries.list_id = $1 AND custom_cbl_entries.issue_id = v.issue_id"#,
                        &[&list_id, &issue_ids, &skipped_values],
                    )
                    .await
                    .map_err(db::query_error)?;
                }
            }
        }

        crate::reading_list::graph_preflight(tx, AuthenticatedUser::from_id(adopter_user_id))
            .await?;
        propagated += 1;
    }

    Ok(EditOutcome {
        propagated_adoption_count: propagated,
    })
}

/// Trusted authored edit (#6288): lock the definition, fence on the expected
/// revision, apply authored fields, then propagate into every adopter's
/// participation in deterministic reader order. Personal state (skipped
/// entries, overlap decisions) is preserved by the participation rebuild;
/// any cycle a propagation would create aborts the whole edit.
pub(crate) async fn edit_definition(
    state: &Arc<AppState>,
    editor: AuthenticatedUser,
    definition_id: i32,
    edit: DefinitionEdit,
) -> Result<EditOutcome, ApiError> {
    let mut connection = db::checkout(state).await?;
    let tx = connection
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    let outcome = edit_definition_tx(&tx, editor, definition_id, edit).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(outcome)
}
