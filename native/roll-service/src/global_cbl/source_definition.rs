//! Source-backed shared definitions (#6290): resolve or create the one
//! shared definition for a CBL source list from its current source
//! entries, at the source revision/hash the caller already checked.

use crate::{
    db,
    global_cbl::{
        definition_writes::{insert_definition_entries, replace_definition_entries_in_tx},
        domain::AuthoredEntryWrite,
    },
    ApiError,
};
use tokio_postgres::Transaction;

/// Lock the shared definition for a CBL source list when one already
/// exists, so a later resolve/create in this transaction is serialized
/// against concurrent definition edits. Plain peek first, lock second.
pub(crate) async fn lock_source_definition_if_present(
    tx: &Transaction<'_>,
    source_list_id: i32,
) -> Result<Option<i32>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT id FROM global_cbl_definitions \
             WHERE source_cbl_source_list_id = $1 \
             ORDER BY (definition_key = 'source_list:' || $1::text) DESC, id ASC \
             LIMIT 1",
            &[&source_list_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else { return Ok(None) };
    let definition_id: i32 = row.get(0);
    tx.query_opt(
        "SELECT id FROM global_cbl_definitions WHERE id = $1 FOR UPDATE",
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(Some(definition_id))
}

async fn ensure_definition_source_link(
    tx: &Transaction<'_>,
    definition_id: i32,
    source_list_id: i32,
    revision_sha: &str,
    content_hash: &str,
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO global_cbl_definition_source_links \
           (definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at) \
         VALUES ($1,$2,$3,$4,NOW()) \
         ON CONFLICT (definition_id, cbl_source_list_id) DO UPDATE SET \
           source_revision_sha = EXCLUDED.source_revision_sha, \
           source_content_hash = EXCLUDED.source_content_hash",
        &[&definition_id, &source_list_id, &revision_sha, &content_hash],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Authored entries for a source list, in source order. Source entries
/// carry no gates/checkpoints, so those authored fields default.
async fn source_authored_entries(
    tx: &Transaction<'_>,
    source_list_id: i32,
) -> Result<Vec<AuthoredEntryWrite>, ApiError> {
    let rows = tx
        .query(
            "SELECT external_issue_identity_id FROM cbl_source_entries \
             WHERE list_id = $1 ORDER BY \"position\", id",
            &[&source_list_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| AuthoredEntryWrite {
            external_issue_identity_id: row.get(0),
            issue_id: None,
            is_checkpoint: false,
            checkpoint_target_issue_ids: Vec::new(),
            gate: "none".to_string(),
        })
        .collect())
}

/// Durable unresolved evidence for source entries with no canonical comic
/// identity yet (mirrors the #6287 backfill so nothing is dropped).
async fn insert_source_unresolved(
    tx: &Transaction<'_>,
    definition_id: i32,
    source_list_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        r#"INSERT INTO global_cbl_definition_unresolved_references
             (definition_id, custom_cbl_list_id, "position",
              external_issue_identity_id, external_series_identity_id,
              series_name, issue_number, volume_year, publication_year,
              evidence_json, created_at)
           SELECT $1, NULL, se."position", se.external_issue_identity_id,
                  se.external_series_identity_id, se.series_name, se.issue_number,
                  se.volume_year, se.publication_year,
                  jsonb_build_object(
                      'source', 'cbl_source_entry',
                      'cbl_source_entry_id', se.id,
                      'cbl_source_list_id', se.list_id,
                      'reason', 'missing_external_issue_identity'),
                  NOW()
           FROM cbl_source_entries se
           WHERE se.list_id = $2 AND se.external_issue_identity_id IS NULL"#,
        &[&definition_id, &source_list_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Resolve the shared definition for a CBL source list, creating it from
/// the current source entries when none exists. When the source revision
/// or hash has moved, the definition header and authored entries follow
/// the source; existing adopters keep their participations until their
/// own adoption/replacement reconciles them (adoption commits never
/// rewrite another reader). The definition row is locked when present,
/// and creation races collapse on the deterministic source key.
pub(crate) async fn resolve_or_create_source_definition(
    tx: &Transaction<'_>,
    authority_user_id: i32,
    source_list_id: i32,
) -> Result<i32, ApiError> {
    let source = tx
        .query_opt(
            "SELECT name, revision_sha, content_hash FROM cbl_source_lists WHERE id = $1",
            &[&source_list_id],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound("CBL source list not found".to_string()))?;
    let source_name: String = source.get(0);
    let source_revision: String = source.get(1);
    let source_hash: String = source.get(2);

    let existing = tx
        .query_opt(
            "SELECT id, source_revision_sha, source_content_hash \
             FROM global_cbl_definitions \
             WHERE source_cbl_source_list_id = $1 \
             ORDER BY (definition_key = 'source_list:' || $1::text) DESC, id ASC \
             LIMIT 1 FOR UPDATE",
            &[&source_list_id],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = existing {
        let definition_id: i32 = row.get(0);
        let current_revision: Option<String> = row.get(1);
        let current_hash: Option<String> = row.get(2);
        if current_revision.as_deref() != Some(source_revision.as_str())
            || current_hash.as_deref() != Some(source_hash.as_str())
        {
            let entries = source_authored_entries(tx, source_list_id).await?;
            tx.execute(
                "UPDATE global_cbl_definitions \
                 SET name = $2, source_revision_sha = $3, source_content_hash = $4, \
                     updated_at = clock_timestamp() \
                 WHERE id = $1",
                &[&definition_id, &source_name, &source_revision, &source_hash],
            )
            .await
            .map_err(db::query_error)?;
            replace_definition_entries_in_tx(tx, definition_id, &entries).await?;
            tx.execute(
                "DELETE FROM global_cbl_definition_unresolved_references \
                 WHERE definition_id = $1 AND evidence_json->>'source' = 'cbl_source_entry'",
                &[&definition_id],
            )
            .await
            .map_err(db::query_error)?;
            insert_source_unresolved(tx, definition_id, source_list_id).await?;
        }
        ensure_definition_source_link(
            tx,
            definition_id,
            source_list_id,
            &source_revision,
            &source_hash,
        )
        .await?;
        return Ok(definition_id);
    }

    let definition_key = format!("source_list:{source_list_id}");
    let inserted = tx
        .query_opt(
            "INSERT INTO global_cbl_definitions \
               (definition_key, name, description, mode, authority_user_id, \
                authority_custom_cbl_list_id, source_cbl_source_list_id, \
                source_revision_sha, source_content_hash, created_at, updated_at) \
             VALUES ($1,$2,NULL,'loose',$3,NULL,$4,$5,$6,NOW(),NOW()) \
             ON CONFLICT (definition_key) DO NOTHING RETURNING id",
            &[
                &definition_key,
                &source_name,
                &authority_user_id,
                &source_list_id,
                &source_revision,
                &source_hash,
            ],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = inserted {
        let definition_id: i32 = row.get(0);
        let entries = source_authored_entries(tx, source_list_id).await?;
        insert_definition_entries(tx, definition_id, &entries).await?;
        insert_source_unresolved(tx, definition_id, source_list_id).await?;
        ensure_definition_source_link(
            tx,
            definition_id,
            source_list_id,
            &source_revision,
            &source_hash,
        )
        .await?;
        Ok(definition_id)
    } else {
        // A concurrent creator won the deterministic key; adopt its row.
        let winner = tx
            .query_one(
                "SELECT id FROM global_cbl_definitions WHERE definition_key = $1 FOR UPDATE",
                &[&definition_key],
            )
            .await
            .map_err(db::query_error)?;
        let definition_id: i32 = winner.get(0);
        ensure_definition_source_link(
            tx,
            definition_id,
            source_list_id,
            &source_revision,
            &source_hash,
        )
        .await?;
        Ok(definition_id)
    }
}
