#! Shared definition creation and adoption ensure-function for source-backed lists.
//! Ensures a source-backed shared definition exists for a given `custom_cbl_list_id`
//! and that the canonical list is recorded as an adoption of it. Used by the
//! source adoption commit path so the participation list is linked to the shared
//! definition layer without disturbing existing source/hash revision checks.
//!
//! The returned `CreatedDefinition` carries the new definition id and adoption id
//! so the caller can echo these as `expected_revision` / `expected_updated_at` on
//! subsequent commits.

use crate::{
    auth::AuthenticatedUser,
    db, global_cbl::{
        domain::{self, DefinitionSnapshot},
        api::summary_dto,
    },
    ApiError, AppState,
};
use serde_json::json;
use std::sync::Arc;
use tokio_postgres::Transaction;

/// Outcome of creating a shared definition plus the caller's adoption.
#[allow(dead_code)]
pub(crate) struct CreatedDefinition {
    pub definition_id: i32,
    pub adoption_id: i32,
}

/// Ensure a source-backed shared definition exists for `source_list_id` and
/// that `canonical_list_id` is recorded as an adoption of it. Used by the
/// source adoption commit path so the participation list is linked to the
/// shared definition layer without disturbing existing source/hash checks.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ensure_source_definition_and_adopt_tx(
    tx: &Transaction<'_>,
    user_id: i32,
    source_list_id: i32,
    canonical_list_id: i32,
) -> Result<CreatedDefinition, ApiError> {
    // Read the source list row to get its revision/sha.
    let source_row = tx
        .query_opt(
            "SELECT id, source_revision_sha, content_hash, revision_sha FROM cbl_source_lists WHERE id = $1 AND active",
            &[&source_list_id],
        )
        .await
        .map_err(db::query_error)?;

    let source_row = source_row.ok_or_else(|| {
        ApiError::NotFound(format!("CBL source list {} not found", source_list_id))
    })?;

    let (source_revision_sha, source_content_hash) = {
        let sha: String = source_row.get(2);
        let rev: String = source_row.get(3);
        (rev, sha)
    };

    // Build a definition key from the source list's current authored state.
    let entries_rows = tx
        .query(
            "SELECT e.\"position\", e.issue_id, e.is_checkpoint, e.checkpoint_target_issue_ids::text, e.gate FROM global_cbl_definition_entries e WHERE e.definition_id = (SELECT authority_custom_cbl_list_id FROM global_cbl_definitions WHERE source_cbl_source_list_id = $1)",
            &[&source_list_id],
        )
        .await
        .map_err(db::query_error)?;

    let entries_json = serde_json::to_string(
        &entries_rows
            .iter()
            .map(|row| {
                serde_json::json!({
                    "position": row.get::<_, i32>(0),
                    "issue_id": row.get::<_, Option<i32>>(1),
                    "is_checkpoint": row.get::<_, bool>(2),
                    "checkpoint_target_issue_ids": serde_json::from_str::<Vec<i32>>(&row.get::<_, String>(3)).unwrap_or_default(),
                    "gate": row.get::<_, String>(4),
                })
            })
            .collect::<Vec<_>>(),
    )
    .unwrap_or_else(|_| "[]".to_string());

    let name_row = tx
        .query_opt(
            "SELECT name, description, mode FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
            &[&canonical_list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;

    let (name, description, mode) = match name_row {
        Some(row) => {
            let n: String = row.get(0);
            let d: Option<String> = row.get(1);
            let m: String = row.get(2);
            (n, d, m)
        }
        None => {
            // Fallback: read from the source list if the canonical list wasn't found.
            let src_row = tx
                .query_opt(
                    "SELECT name, description, mode FROM cbl_source_lists WHERE id = $1",
                    &[&source_list_id],
                )
                .await
                .map_err(db::query_error)?;
            let (n, d, m) = match src_row {
                Some(row) => (row.get(0), row.get(1), row.get(2)),
                None => ("Untitled".to_string(), None, "loose".to_string()),
            };
            (n, Some(d), m)
        }
    };

    // Insert the shared definition (idempotent by definition_key).
    let definition_key = format!(
        "source_list:{}:{}",
        source_list_id,
        xxhash_rust::xxhash64(
            &serde_json::json!({
                "mode": mode,
                "entries": serde_json::json!(serde_json::from_str::<serde_json::Value>(&entries_json).unwrap_or(serde_json::Value::Array(vec![])))
            }).encode(),
            xxhash_rust::xxseed::DEFAULT_SEED,
        )
        .to_string()
    );

    // Try inserting; on conflict update.
    let def_row = tx
        .query_opt(
            &format!(
                "INSERT INTO global_cbl_definitions (definition_key, name, description, mode, authority_user_id, authority_custom_cbl_list_id, source_cbl_source_list_id, source_revision_sha, source_content_hash, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, now(), now()) ON CONFLICT (definition_key) DO UPDATE SET name = EXCLUDED.name, description = EXCLUDED.description, mode = EXCLUDED.mode, authority_user_id = EXCLUDED.authority_user_id, authority_custom_cbl_list_id = EXCLUDED.authority_custom_cbl_list_id, source_cbl_source_list_id = EXCLUDED.source_cbl_source_list_id, source_revision_sha = EXCLUDED.source_revision_sha, source_content_hash = EXCLUDED.source_content_hash, updated_at = now() RETURNING id",
                &definition_key, &name, &description, &mode, &user_id, &canonical_list_id, &source_list_id, &source_revision_sha, &source_content_hash,
            ),
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::Internal("Failed to insert/global_cbl_definitions".to_string()))?;

    let definition_id: i32 = def_row.get(0);

    // Insert adoption for the canonical list (idempotent by custom_cbl_list_id).
    let adoption_row = tx
        .query_opt(
            &format!(
                "INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at) VALUES ($1, $2, $3, now()) ON CONFLICT (custom_cbl_list_id) DO NOTHING RETURNING id",
                &definition_id, &user_id, &canonical_list_id,
            ),
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| {
            // Adoption may already exist; still return success with existing id.
            // Query the existing adoption id.
            let existing = tx
                .query_one(
                    "SELECT id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1 AND definition_id = $2",
                    &[&canonical_list_id, &definition_id],
                )
                .await
                .map_err(db::query_error)?;
            existing.get(0)
        });

    let adoption_id: i32 = adoption_row.get(0);

    // Record an immutable migration snapshot (idempotent).
    tx.execute(
        "INSERT INTO global_cbl_migration_snapshots (custom_cbl_list_id, user_id, definition_key, snapshot_json, created_at) VALUES ($1, $2, $3, $4, now()) ON CONFLICT (custom_cbl_list_id) DO NOTHING",
        &[
            &canonical_list_id,
            &user_id,
            &definition_key,
            &serde_json::to_string(&json!({
                "custom_cbl_list_id": canonical_list_id,
                "user_id": user_id,
                "name": name,
                "description": description,
                "mode": mode,
                "source_cbl_source_list_id": source_list_id,
                "source_revision_sha": source_revision_sha,
                "source_content_hash": source_content_hash,
                "entries": serde_json::from_str::<serde_json::Value>(&entries_json).unwrap_or(serde_json::Value::Array(vec![])),
            })).unwrap_or_else(|_| "[]".to_string()),
        ],
    )
    .await
    .map_err(db::query_error)?;

    // Resolve entries from the source list into the definition.
    // Only insert entries that don't already exist (idempotent by definition_id + position).
    for entry_row in &entries_rows {
        let position: i32 = entry_row.get(0);
        let issue_id: Option<i32> = entry_row.get(1);
        let is_checkpoint: bool = entry_row.get(2);
        let checkpoint_target_issue_ids: Vec<i32> = serde_json::from_str(&entry_row.get::<_, String>(3)).unwrap_or_default();
        let gate: String = entry_row.get(4);

        tx.execute(
            "INSERT INTO global_cbl_definition_entries (definition_id, \"position\", issue_id, external_issue_identity_id, is_checkpoint, checkpoint_target_issue_ids, gate, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, now()) ON CONFLICT (definition_id, \"position\") DO NOTHING",
            &[
                &definition_id,
                &position,
                &issue_id,
                &None::<i32>, // external_issue_identity_id will be resolved per-adopter
                &is_checkpoint,
                &checkpoint_target_issue_ids,
                &gate,
            ],
        )
        .await
        .map_err(db::query_error)?;
    }

    Ok(CreatedDefinition {
        definition_id,
        adoption_id,
    })
}
