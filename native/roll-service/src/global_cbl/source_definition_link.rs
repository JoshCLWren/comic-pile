//! Source-backed shared-definition linking and legacy adoption upgrade.
//!
//! These helpers run inside the caller's existing transactions so participation
//! linking and legacy adoption upgrades remain atomic with the surrounding
//! Reading List, replacement, or adoption-commit writes.

use crate::{db, ApiError};
use tokio_postgres::Transaction;

/// Ensure a source-backed shared definition exists for `source_list_id` and
/// that `canonical_list_id` is recorded as an adoption of it. Used by the
/// source adoption commit path so the participation list is linked to the
/// shared definition layer without disturbing existing source/hash checks.
///
/// When a definition already exists, locks it, verifies/updates revision/hash,
/// replaces entries, and uses the request's name for the participation.
/// Fails if the list is already adopted to a different definition.
///
/// If `skip_updated_at` is true, the caller's `custom_cbl_lists.updated_at`
/// is not advanced; the caller manages the version token (e.g., replacement
/// commit captures the version before linking).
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
    skip_updated_at: bool,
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
            // Optionally skip advancing updated_at when the caller manages the version token.
            if skip_updated_at {
                tx.execute(
                    "UPDATE custom_cbl_lists SET name = COALESCE(NULLIF($2, ''), name) WHERE id = $1",
                    &[&canonical_list_id, &name],
                )
                .await
                .map_err(db::query_error)?;
            } else {
                tx.execute(
                    "UPDATE custom_cbl_lists SET name = COALESCE(NULLIF($2, ''), name), updated_at = clock_timestamp() WHERE id = $1",
                    &[&canonical_list_id, &name],
                )
                .await
                .map_err(db::query_error)?;
            }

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

/// Link an existing participation list to its source-backed shared definition
/// from the source adoption commit path, mapping failures onto that path's
/// commit error so no partial adoption is reported.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn link_source_definition_for_adoption(
    tx: &Transaction<'_>,
    user_id: i32,
    source_list_id: i32,
    canonical_list_id: i32,
    name: &str,
    adopted_issue_ids: &[i32],
    revision_sha: &str,
    content_hash: &str,
) -> Result<(), crate::issue_identity::CommitErr> {
    ensure_source_definition_and_adopt_tx(
        tx,
        user_id,
        source_list_id,
        canonical_list_id,
        name,
        adopted_issue_ids,
        revision_sha,
        content_hash,
        false,
    )
    .await
    .map_err(|e| {
        if e.is_database_unavailable() {
            crate::issue_identity::CommitErr::Db(e)
        } else {
            crate::issue_identity::CommitErr::Unexpected(format!("ensure shared definition: {e}"))
        }
    })
}
