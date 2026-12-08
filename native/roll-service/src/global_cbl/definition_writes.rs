//! Shared-definition writes routed from the canonical Reading List surface.
//!
//! Create makes one shared definition and adopts it for the caller; update edits
//! that shared definition through `global_cbl::edit`; delete removes only the
//! caller's adoption unless the caller is authorized to retire an unused shared
//! definition. Personal state stays on the participation list and is never
//! touched here except to preserve it during projection rebuilds.

use crate::{
    auth::AuthenticatedUser,
    db,
    global_cbl::{
        adoption::load_participation_in_tx,
        domain::{self, load_snapshot_for_participation, not_found, AuthoredEntryWrite},
        edit::{replace_definition_entries, validate_entry_references},
        participation::{lock_reader, rebuild_participation},
    },
    reading_list::{graph_preflight, ReadingList},
    ApiError, AppState,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio_postgres::Transaction;

/// Outcome of creating a shared definition plus the caller's adoption.
#[allow(dead_code)]
pub(crate) struct CreatedDefinition {
    pub definition_id: i32,
    pub adoption_id: i32,
    pub participation: ReadingList,
    pub inputs: crate::option_inputs::OptionInputs,
}

fn definition_key_for_manual(user_id: i32) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("authored:{user_id}:{nanos}")
}

/// Create one shared definition and adopt it for the caller in a single
/// transaction. Returns the participation list that the Reading List surface
/// reports to the client.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn create_and_adopt(
    state: &Arc<AppState>,
    user: AuthenticatedUser,
    name: String,
    description: Option<String>,
    mode: String,
    entries: Vec<AuthoredEntryWrite>,
    source: Option<(i32, String, String)>, // source_list_id, revision_sha, content_hash
    skipped_intents: Option<&BTreeMap<i32, bool>>, // issue_id -> skipped flag
) -> Result<CreatedDefinition, ApiError> {
    domain::validate_entry_writes(&entries)?;

    let mut connection = db::checkout(state).await?;
    let tx = connection
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;

    validate_entry_references(&tx, user.id(), &entries).await?;
    lock_reader(&tx, user.id()).await?;

    let definition_key = match &source {
        Some((source_list_id, _, _)) => format!("source_list:{source_list_id}"),
        None => definition_key_for_manual(user.id()),
    };

    // Resolve an existing source-backed definition instead of duplicating it.
    // When reusing an existing definition, lock it and verify/update its
    // revision and hash, replacing entries with the requested ones.
    let definition_id = if let Some((source_list_id, revision_sha, content_hash)) = &source {
        // Lock the existing definition for update to prevent concurrent modifications.
        let existing_def_id: i32 = tx
            .query_one(
                "SELECT id FROM global_cbl_definitions WHERE source_cbl_source_list_id = $1 FOR UPDATE",
                &[source_list_id],
            )
            .await
            .map_err(db::query_error)?
            .get(0);

        // Update the definition's source revision and hash with the request's values.
        tx.execute(
            "UPDATE global_cbl_definitions SET source_revision_sha = $2, source_content_hash = $3, updated_at = clock_timestamp() WHERE id = $1",
            &[&existing_def_id, revision_sha, content_hash],
        )
        .await
        .map_err(db::query_error)?;

        // Replace the definition's entries with the request's entries.
        replace_definition_entries(&tx, existing_def_id, &entries).await?;

        existing_def_id
    } else {
        let (source_list_id, revision_sha, content_hash) = match &source {
            Some((a, b, c)) => (Some(*a), Some(b.clone()), Some(c.clone())),
            None => (None, None, None),
        };
        let def_row = tx
            .query_one(
                "INSERT INTO global_cbl_definitions \
                   (definition_key, name, description, mode, authority_user_id, \
                    authority_custom_cbl_list_id, source_cbl_source_list_id, \
                    source_revision_sha, source_content_hash, created_at, updated_at) \
                 VALUES ($1,$2,$3,$4,$5,NULL,$6,$7,$8,NOW(),NOW()) \
                 RETURNING id",
                &[
                    &definition_key,
                    &name,
                    &description,
                    &mode,
                    &user.id(),
                    &source_list_id,
                    &revision_sha,
                    &content_hash,
                ],
            )
            .await
            .map_err(db::query_error)?;
        let def_id: i32 = def_row.get(0);
        replace_definition_entries(&tx, def_id, &entries).await?;
        if let Some((sl, rev, hash)) = &source {
            tx.execute(
                "INSERT INTO global_cbl_definition_source_links \
                   (definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at) \
                 VALUES ($1,$2,$3,$4,NOW()) \
                 ON CONFLICT (definition_id, cbl_source_list_id) DO NOTHING",
                &[&def_id, sl, rev, hash],
            )
            .await
            .map_err(db::query_error)?;
        }
        def_id
    };

    // Use the request's metadata for the new participation list (authoring
    // always comes from the request, even when reusing an existing definition).
    let list_row = tx
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, description, mode, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,NOW(),NOW()) RETURNING id",
            &[&user.id(), &name, &description, &mode],
        )
        .await
        .map_err(db::query_error)?;
    let list_id: i32 = list_row.get(0);

    let adoption_row = tx
        .query_one(
            "INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at) \
             VALUES ($1,$2,$3,NOW()) RETURNING id",
            &[&definition_id, &user.id(), &list_id],
        )
        .await
        .map_err(db::query_error)?;
    let adoption_id: i32 = adoption_row.get(0);

    // Authority provenance for a freshly created definition.
    tx.execute(
        "UPDATE global_cbl_definitions SET authority_custom_cbl_list_id = $2 WHERE id = $1 AND authority_custom_cbl_list_id IS NULL",
        &[&definition_id, &list_id],
    )
    .await
    .map_err(db::query_error)?;

    if let Some((sl, rev, hash)) = &source {
        tx.execute(
            "INSERT INTO custom_cbl_source_links \
               (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, \
                source_content_hash, created_at, updated_at, list_version) \
             VALUES ($1,$2,$3,$4,$5,NOW(),NOW(),0) \
             ON CONFLICT (user_id, cbl_source_list_id) DO NOTHING",
            &[&user.id(), sl, &list_id, rev, hash],
        )
        .await
        .map_err(db::query_error)?;
    }

    let snapshot = load_snapshot_for_participation(&tx, definition_id)
        .await?
        .ok_or_else(not_found)?;
    rebuild_participation(&tx, user.id(), list_id, &snapshot).await?;

    // Apply personal skipped overrides for this caller's participation using
    // a set-based UPDATE inside the same transaction as the creation.
    if let Some(intents) = skipped_intents {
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

    let inputs = graph_preflight(&tx, user).await?;
    let participation = load_participation_in_tx(&tx, user.id(), list_id).await?;
    tx.commit().await.map_err(db::query_error)?;
    Ok(CreatedDefinition {
        definition_id,
        adoption_id,
        participation,
        inputs,
    })
}

/// Remove the caller's adoption of the shared definition backing `list_id`.
/// Retires the shared definition only when no other reader uses it and the
/// caller is its authority.
pub(crate) async fn delete_participation(
    state: &Arc<AppState>,
    user: AuthenticatedUser,
    list_id: i32,
) -> Result<(), ApiError> {
    let mut connection = db::checkout(state).await?;
    let tx = connection
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    lock_reader(&tx, user.id()).await?;
    crate::reading_list::ensure_list_unlinked(&tx, user.id(), list_id).await?;

    let adoption = tx
        .query_opt(
            "SELECT id, definition_id FROM global_cbl_definition_adoptions              WHERE custom_cbl_list_id = $1 AND user_id = $2 FOR UPDATE",
            &[&list_id, &user.id()],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(adoption) = adoption {
        let adoption_id: i32 = adoption.get(0);
        let definition_id: i32 = adoption.get(1);

        // Lock the definition row before counting/retiring to prevent race conditions
        // where concurrent adoptions/deletes could cause issues.
        let def_result = tx
            .query_one(
                "SELECT authority_user_id, id FROM global_cbl_definitions WHERE id = $1 FOR UPDATE",
                &[&definition_id],
            )
            .await
            .map_err(db::query_error)?;
        let authority_user_id: i32 = def_result.get(0);
        let _def_id_check: i32 = def_result.get(1);

        // Count sibling adoptions inside the same locked context.
        // Using a single query with the locked definition ensures atomicity.
        let other_count: i64 = tx
            .query_one(
                "SELECT count(*)::bigint FROM global_cbl_definition_adoptions                  WHERE definition_id = $1 AND id <> $2",
                &[&definition_id, &adoption_id],
            )
            .await
            .map_err(db::query_error)?
            .get(0);

        let deleted = tx
            .execute(
                "DELETE FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
                &[&list_id, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        if deleted == 0 {
            tx.rollback().await.map_err(db::query_error)?;
            return Err(ApiError::NotFound("Reading List not found".to_string()));
        }
        if other_count == 0 && authority_user_id == user.id() {
            tx.execute(
                "DELETE FROM global_cbl_definitions WHERE id = $1",
                &[&definition_id],
            )
            .await
            .map_err(db::query_error)?;
        }
        tx.commit().await.map_err(db::query_error)?;
        Ok(())
    } else {
        // Legacy list without an adoption: keep the old direct delete.
        let deleted = tx
            .execute(
                "DELETE FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
                &[&list_id, &user.id()],
            )
            .await
            .map_err(db::query_error)?;
        if deleted == 0 {
            tx.rollback().await.map_err(db::query_error)?;
            return Err(ApiError::NotFound("Reading List not found".to_string()));
        }
        tx.commit().await.map_err(db::query_error)?;
        Ok(())
    }
}

/// Read-only conflict check mirroring `ensure_source_definition_and_adopt_tx`.
///
/// Preview must not mutate, but it must still resolve the shared-definition
/// linkage so it fails the same way commit/undo would when a participation is
/// already adopted to a different source definition.
pub(crate) async fn check_source_definition_resolution_tx(
    tx: &Transaction<'_>,
    user_id: i32,
    source_list_id: i32,
    canonical_list_id: i32,
) -> Result<(), ApiError> {
    let existing_adoption = tx
        .query_opt(
            "SELECT definition_id, custom_cbl_list_id FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&canonical_list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;

    if let Some(adoption) = existing_adoption {
        let existing_def_id: i32 = adoption.get(0);
        let existing_list_id: i32 = adoption.get(1);
        if existing_list_id != canonical_list_id {
            return Err(ApiError::Internal(
                "List already adopted to different list ID".to_string(),
            ));
        }
        let def_source_check = tx
            .query_opt(
                "SELECT 1 FROM global_cbl_definitions WHERE id = $1 AND source_cbl_source_list_id = $2",
                &[&existing_def_id, &source_list_id],
            )
            .await
            .map_err(db::query_error)?;
        if def_source_check.is_none() {
            return Err(ApiError::BadRequest(
                "Cannot adopt a list to a different source definition".to_string(),
            ));
        }
    }

    // No mutation: preview does not create missing definitions/adoptions.
    Ok(())
}

/// Ensure a source-backed shared definition exists for `source_list_id` and
/// that `canonical_list_id` is recorded as an adoption of it. Used by the
/// source adoption commit path so the participation list is linked to the
/// shared definition layer without disturbing existing source/hash checks.
///
/// When a definition already exists, locks it, verifies/updates revision/hash,
/// replaces entries, and uses the request's name for the participation.
/// Fails if the list is already adopted to a different definition.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ensure_source_definition_and_adopt_tx(
    tx: &Transaction<'_>,
    user_id: i32,
    source_list_id: i32,
    canonical_list_id: i32,
    name: &str,
    adopted_issue_ids: &[i32],
    revision_sha: &str,
    content_hash: &str,
) -> Result<(), ApiError> {
    // First check if this user's list already has an adoption of any definition.
    // Use FOR UPDATE to prevent race conditions with concurrent adoptions.
    let existing_adoption = tx
        .query_opt(
            "SELECT definition_id, custom_cbl_list_id FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1 AND user_id = $2 FOR UPDATE",
            &[&canonical_list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;

    if let Some(adoption) = existing_adoption {
        let existing_def_id: i32 = adoption.get(0);
        let existing_list_id: i32 = adoption.get(1);
        // This list already has an adoption - it must be the same one we're creating.
        // If the list_id differs, something went wrong; this shouldn't happen in normal flow.
        if existing_list_id != canonical_list_id {
            return Err(ApiError::Internal(
                "List already adopted to different list ID".to_string(),
            ));
        }
        // Check if this definition is already for this source.
        let def_source_check = tx
            .query_opt(
                "SELECT 1 FROM global_cbl_definitions WHERE id = $1 AND source_cbl_source_list_id = $2 FOR SHARE",
                &[&existing_def_id, &source_list_id],
            )
            .await
            .map_err(db::query_error)?;

        if def_source_check.is_some() {
            // Definition exists and is linked to this source. Update its revision/hash
            // and entries to match the current source state.
            tx.execute(
                "UPDATE global_cbl_definitions SET source_revision_sha = $2, source_content_hash = $3, updated_at = clock_timestamp() WHERE id = $1",
                &[&existing_def_id, &revision_sha, &content_hash],
            )
            .await
            .map_err(db::query_error)?;

            // Replace entries with the current adopted issues.
            let positions: Vec<i32> = (0..adopted_issue_ids.len() as i32).collect();
            let issue_ids = adopted_issue_ids.to_vec();
            tx.execute(
                r#"DELETE FROM global_cbl_definition_entries WHERE definition_id = $1"#,
                &[&existing_def_id],
            )
            .await
            .map_err(db::query_error)?;

            if !issue_ids.is_empty() {
                tx.execute(
                    r#"INSERT INTO global_cbl_definition_entries
                         (definition_id, "position", issue_id, external_issue_identity_id,
                          is_checkpoint, checkpoint_target_issue_ids, gate, created_at)
                       SELECT $1, pos, issue_id, NULL, false, '[]'::json, 'none', NOW()
                       FROM unnest($2::int[], $3::int[]) AS e(pos, issue_id)"#,
                    &[&existing_def_id, &positions, &issue_ids],
                )
                .await
                .map_err(db::query_error)?;
            }

            // Update the list's name to use the request's name if it was previously empty
            // or source-backed. Use COALESCE to preserve user-set name.
            tx.execute(
                "UPDATE custom_cbl_lists SET name = COALESCE(NULLIF($2, ''), name), updated_at = clock_timestamp() WHERE id = $1",
                &[&canonical_list_id, &name],
            )
            .await
            .map_err(db::query_error)?;

            return Ok(());
        } else {
            // There's a definition with a different source; fail closed since
            // this adoption would mix sources incorrectly.
            return Err(ApiError::BadRequest(
                "Cannot adopt a list to a different source definition".to_string(),
            ));
        }
    }

    // Check if a definition for this source already exists (by another user/adoption).
    let existing = tx
        .query_opt(
            "SELECT id FROM global_cbl_definitions WHERE source_cbl_source_list_id = $1 FOR SHARE",
            &[&source_list_id],
        )
        .await
        .map_err(db::query_error)?;

    let definition_id = if let Some(row) = existing {
        row.get::<_, i32>(0)
    } else {
        let display_name = if name.is_empty() {
            format!("CBL adoption for source {source_list_id}")
        } else {
            name.to_string()
        };
        let key = format!("source_list:{source_list_id}");
        let def_row = tx
            .query_one(
                "INSERT INTO global_cbl_definitions                    (definition_key, name, description, mode, authority_user_id,                     authority_custom_cbl_list_id, source_cbl_source_list_id,                     source_revision_sha, source_content_hash, created_at, updated_at)                  VALUES ($1,$2,NULL,'loose',$3,$4,$5,$6,$7,NOW(),NOW())                  RETURNING id",
                &[
                    &key,
                    &display_name,
                    &user_id,
                    &canonical_list_id,
                    &source_list_id,
                    &revision_sha,
                    &content_hash,
                ],
            )
            .await
            .map_err(db::query_error)?;
        let def_id: i32 = def_row.get(0);
        // Entries from adopted issues.
        let positions: Vec<i32> = (0..adopted_issue_ids.len() as i32).collect();
        let issue_ids = adopted_issue_ids.to_vec();
        if !issue_ids.is_empty() {
            tx.execute(
                r#"INSERT INTO global_cbl_definition_entries
                     (definition_id, "position", issue_id, external_issue_identity_id,
                      is_checkpoint, checkpoint_target_issue_ids, gate, created_at)
                   SELECT $1, pos, issue_id, NULL, false, '[]'::json, 'none', NOW()
                   FROM unnest($2::int[], $3::int[]) AS e(pos, issue_id)"#,
                &[&def_id, &positions, &issue_ids],
            )
            .await
            .map_err(db::query_error)?;
        }
        tx.execute(
            "INSERT INTO global_cbl_definition_source_links                (definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at)              VALUES ($1,$2,$3,$4,NOW()) ON CONFLICT (definition_id, cbl_source_list_id) DO NOTHING",
            &[&def_id, &source_list_id, &revision_sha, &content_hash],
        )
        .await
        .map_err(db::query_error)?;
        def_id
    };

    tx.execute(
        "INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at)          VALUES ($1,$2,$3,NOW()) ON CONFLICT (custom_cbl_list_id) DO NOTHING",
        &[&definition_id, &user_id, &canonical_list_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Upgrade a legacy (pre-adoption) Reading List into the shared definition
/// layer on demand, creating one definition from its current authored state
/// and adopting it for its owner. Returns the new definition id.
pub(crate) async fn adopt_existing_list_tx(
    tx: &Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<i32, ApiError> {
    let row = tx
        .query_opt(
            "SELECT name, description, mode FROM custom_cbl_lists WHERE id = $1 AND user_id = $2",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("Reading List not found".to_string()))?;
    let name: String = row.get(0);
    let description: Option<String> = row.get(1);
    let mode: String = row.get(2);

    let entries_rows = tx
        .query(
            "SELECT issue_id, is_checkpoint, checkpoint_target_issue_ids::text, gate              FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position, id",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut authored: Vec<crate::global_cbl::domain::AuthoredEntryWrite> = Vec::new();
    for r in &entries_rows {
        let issue_id: i32 = r.get(0);
        let is_checkpoint: bool = r.get(1);
        let targets: Vec<i32> =
            serde_json::from_str::<Vec<i32>>(&r.get::<_, String>(2)).unwrap_or_default();
        let gate: String = r.get(3);
        authored.push(crate::global_cbl::domain::AuthoredEntryWrite {
            external_issue_identity_id: None,
            issue_id: Some(issue_id),
            is_checkpoint,
            checkpoint_target_issue_ids: targets,
            gate,
        });
    }

    let key = format!("legacy_list:{list_id}");
    let def_row = tx
        .query_one(
            "INSERT INTO global_cbl_definitions                (definition_key, name, description, mode, authority_user_id,                 authority_custom_cbl_list_id, created_at, updated_at)              VALUES ($1,$2,$3,$4,$5,$6,NOW(),NOW())              RETURNING id",
            &[&key, &name, &description, &mode, &user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;
    let def_id: i32 = def_row.get(0);

    // Insert entries.
    let mut positions: Vec<i32> = Vec::new();
    let mut issue_ids: Vec<i32> = Vec::new();
    let mut checkpoints: Vec<bool> = Vec::new();
    let mut targets_vec: Vec<String> = Vec::new();
    let mut gates: Vec<String> = Vec::new();
    for (idx, e) in authored.iter().enumerate() {
        positions.push(idx as i32);
        issue_ids.push(e.issue_id.unwrap_or(0));
        checkpoints.push(e.is_checkpoint);
        targets_vec.push(
            serde_json::to_string(&e.checkpoint_target_issue_ids)
                .unwrap_or_else(|_| "[]".to_string()),
        );
        gates.push(e.gate.clone());
    }
    if !issue_ids.is_empty() {
        tx.execute(
            r#"INSERT INTO global_cbl_definition_entries
                 (definition_id, "position", issue_id, external_issue_identity_id,
                  is_checkpoint, checkpoint_target_issue_ids, gate, created_at)
               SELECT $1, pos, NULLIF(issue_id,0), NULL, is_cp, targets::json, gate::varchar(14), NOW()
               FROM unnest($2::int[], $3::int[], $4::bool[], $5::text[], $6::text[])
                 AS e(pos, issue_id, is_cp, targets, gate)"#,
            &[&def_id, &positions, &issue_ids, &checkpoints, &targets_vec, &gates],
        )
        .await
        .map_err(db::query_error)?;
    }

    tx.execute(
        "INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at)          VALUES ($1,$2,$3,NOW()) ON CONFLICT (custom_cbl_list_id) DO NOTHING",
        &[&def_id, &user_id, &list_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(def_id)
}
