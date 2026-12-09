//! Shared-definition writes behind the existing Reading List surface (#6290).
//!
//! Every v2 Reading List writer routes authored changes through here: one
//! `global_cbl_definitions` row is the only authored definition, and each
//! reader's `custom_cbl_lists` row is a personal participation container
//! linked by a `global_cbl_definition_adoptions` row. Create makes the
//! definition and adopts it for the caller; an authority update edits the
//! definition and propagates it to every adopter in the caller's
//! transaction; delete removes only the caller's adoption unless the
//! authority is retiring a definition nobody else uses.
//!
//! Lock order is the one already used by adoption/edit: definition row
//! first, then the per-reader advisory lock, then participation rows.
//! Callers peek at the linked definition with a plain read (no lock held)
//! so they can take the definition lock before any reader lock.
//!
//! Personal state never enters the definition: entry `skipped` flags and
//! overlap decisions stay on the reader's participation. Propagation
//! rebuilds authored fields only (see `participation`), preserving those
//! fields by mapped issue id.

use crate::{
    auth::AuthenticatedUser,
    db,
    global_cbl::{
        domain::{load_snapshot, AuthoredEntryWrite, DefinitionSnapshot},
        participation::{lock_reader, rebuild_participation},
    },
    reading_list::graph_preflight,
    ApiError,
};
use std::collections::{BTreeMap, HashMap};
use tokio_postgres::Transaction;

/// A definition linked to one participation list, as peeked without locks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinkedDefinitionPeek {
    pub definition_id: i32,
    pub authority_user_id: i32,
}

/// Plain (unlocked) read of the definition adopted by `list_id` for
/// `user_id`. Callers use this only to learn which definition row to lock
/// first; the authoritative re-check happens under the definition lock.
pub(crate) async fn peek_linked_definition(
    tx: &Transaction<'_>,
    list_id: i32,
    user_id: i32,
) -> Result<Option<LinkedDefinitionPeek>, ApiError> {
    let row = tx
        .query_opt(
            "SELECT d.id, d.authority_user_id \
             FROM global_cbl_definition_adoptions a \
             JOIN global_cbl_definitions d ON d.id = a.definition_id \
             WHERE a.custom_cbl_list_id = $1 AND a.user_id = $2",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| LinkedDefinitionPeek {
        definition_id: row.get(0),
        authority_user_id: row.get(1),
    }))
}

/// The definition id linked to a list, if any (unlocked read).
pub(crate) async fn linked_definition_id(
    tx: &Transaction<'_>,
    list_id: i32,
    user_id: i32,
) -> Result<Option<i32>, ApiError> {
    Ok(peek_linked_definition(tx, list_id, user_id)
        .await?
        .map(|peek| peek.definition_id))
}

/// Lock the definition linked to a list (`FOR UPDATE`) and return its
/// snapshot plus revision token. The caller must not hold a reader lock
/// yet: definition-first is the shared lock order.
pub(crate) async fn lock_linked_definition(
    tx: &Transaction<'_>,
    list_id: i32,
    user_id: i32,
) -> Result<Option<(DefinitionSnapshot, String)>, ApiError> {
    let Some(peek) = peek_linked_definition(tx, list_id, user_id).await? else {
        return Ok(None);
    };
    lock_definition_by_id(tx, peek.definition_id).await
}

/// Lock one definition row (`FOR UPDATE`); `None` when it does not exist.
pub(crate) async fn lock_definition_by_id(
    tx: &Transaction<'_>,
    definition_id: i32,
) -> Result<Option<(DefinitionSnapshot, String)>, ApiError> {
    load_snapshot(tx, definition_id, true).await
}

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

/// Confirmed external issue identity per owned issue, first mapping wins.
/// One set-based probe for the whole authored entry set.
async fn external_identity_map(
    tx: &Transaction<'_>,
    issue_ids: &[i32],
) -> Result<HashMap<i32, i32>, ApiError> {
    if issue_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = tx
        .query(
            "SELECT issue_id, external_identity_id \
             FROM issue_external_identity_mappings \
             WHERE issue_id = ANY($1::int[]) AND status = 'confirmed' \
             ORDER BY id",
            &[&issue_ids.to_vec()],
        )
        .await
        .map_err(db::query_error)?;
    let mut map = HashMap::new();
    for row in rows {
        let issue_id: i32 = row.get(0);
        let external_id: i32 = row.get(1);
        map.entry(issue_id).or_insert(external_id);
    }
    Ok(map)
}

/// Fill missing `external_issue_identity_id` references from each entry's
/// local issue id using confirmed mappings (one query for all entries).
pub(crate) async fn fill_external_identities(
    tx: &Transaction<'_>,
    entries: &mut [AuthoredEntryWrite],
) -> Result<(), ApiError> {
    let issue_ids: Vec<i32> = entries.iter().filter_map(|entry| entry.issue_id).collect();
    let map = external_identity_map(tx, &issue_ids).await?;
    for entry in entries.iter_mut() {
        if entry.external_issue_identity_id.is_none() {
            if let Some(issue_id) = entry.issue_id {
                entry.external_issue_identity_id = map.get(&issue_id).copied();
            }
        }
    }
    Ok(())
}

/// Authored entries mirroring a participation list's current authored
/// fields (personal `skipped` deliberately excluded). Used to link a
/// legacy unlinked list to its first shared definition on write.
pub(crate) async fn authored_entries_from_participation(
    tx: &Transaction<'_>,
    list_id: i32,
) -> Result<Vec<AuthoredEntryWrite>, ApiError> {
    let rows = tx
        .query(
            "SELECT issue_id, is_checkpoint, checkpoint_target_issue_ids::text, gate \
             FROM custom_cbl_entries WHERE list_id = $1 ORDER BY \"position\", id",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    let mut entries: Vec<AuthoredEntryWrite> = rows
        .iter()
        .map(|row| AuthoredEntryWrite {
            external_issue_identity_id: None,
            issue_id: Some(row.get(0)),
            is_checkpoint: row.get(1),
            checkpoint_target_issue_ids: serde_json::from_str::<Vec<i32>>(&row.get::<_, String>(2))
                .unwrap_or_default(),
            gate: row.get(3),
        })
        .collect();
    fill_external_identities(tx, &mut entries).await?;
    Ok(entries)
}

/// Replace a definition's authored entry sequence with one set-based
/// insert (positions are the authored order).
pub(crate) async fn replace_definition_entries_in_tx(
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
    insert_definition_entries(tx, definition_id, entries).await
}

/// Insert authored entries for a definition in one set-based statement.
pub(crate) async fn insert_definition_entries(
    tx: &Transaction<'_>,
    definition_id: i32,
    entries: &[AuthoredEntryWrite],
) -> Result<(), ApiError> {
    if entries.is_empty() {
        return Ok(());
    }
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

/// Header fields for a newly created shared definition.
pub(crate) struct CreateDefinition<'a> {
    pub definition_key: String,
    pub name: &'a str,
    pub description: Option<&'a str>,
    pub mode: &'a str,
    pub authority_user_id: i32,
    pub authority_custom_cbl_list_id: Option<i32>,
    pub source_cbl_source_list_id: Option<i32>,
    pub source_revision_sha: Option<&'a str>,
    pub source_content_hash: Option<&'a str>,
    pub entries: &'a [AuthoredEntryWrite],
}

/// Insert one shared definition plus its authored entries. The caller
/// links the participation row with `set_list_definition_link`.
pub(crate) async fn create_definition(
    tx: &Transaction<'_>,
    definition: &CreateDefinition<'_>,
) -> Result<i32, ApiError> {
    let row = tx
        .query_one(
            "INSERT INTO global_cbl_definitions \
               (definition_key, name, description, mode, authority_user_id, \
                authority_custom_cbl_list_id, source_cbl_source_list_id, \
                source_revision_sha, source_content_hash, created_at, updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,NOW(),NOW()) RETURNING id",
            &[
                &definition.definition_key,
                &definition.name,
                &definition.description,
                &definition.mode,
                &definition.authority_user_id,
                &definition.authority_custom_cbl_list_id,
                &definition.source_cbl_source_list_id,
                &definition.source_revision_sha,
                &definition.source_content_hash,
            ],
        )
        .await
        .map_err(db::query_error)?;
    let definition_id: i32 = row.get(0);
    insert_definition_entries(tx, definition_id, definition.entries).await?;
    Ok(definition_id)
}

/// Create a custom (non-source) shared definition authored by `user_id`.
/// The key is a durable distinct identity per creation, so two lists that
/// happen to share a name and content never collapse into one definition.
pub(crate) async fn create_authored_definition(
    tx: &Transaction<'_>,
    user_id: i32,
    authority_custom_cbl_list_id: Option<i32>,
    name: &str,
    description: Option<&str>,
    mode: &str,
    entries: &[AuthoredEntryWrite],
) -> Result<i32, ApiError> {
    create_definition(
        tx,
        &CreateDefinition {
            definition_key: format!("authored:{}", uuid::Uuid::new_v4().simple()),
            name,
            description,
            mode,
            authority_user_id: user_id,
            authority_custom_cbl_list_id,
            source_cbl_source_list_id: None,
            source_revision_sha: None,
            source_content_hash: None,
            entries,
        },
    )
    .await
}

/// Point a participation list at a definition: replace any previous
/// adoption link for the list (one adoption per list), keep an identical
/// link untouched. Other readers' adoptions are never touched.
pub(crate) async fn set_list_definition_link(
    tx: &Transaction<'_>,
    definition_id: i32,
    user_id: i32,
    list_id: i32,
) -> Result<(), ApiError> {
    let existing = tx
        .query_opt(
            "SELECT definition_id FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(row) = existing {
        if row.get::<_, i32>(0) == definition_id {
            return Ok(());
        }
        tx.execute(
            "DELETE FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    }
    tx.execute(
        "INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at) \
         VALUES ($1,$2,$3,NOW())",
        &[&definition_id, &user_id, &list_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Remove a list's adoption link only (used when restoring a snapshot
/// whose before-state had no shared definition).
pub(crate) async fn remove_list_definition_link(
    tx: &Transaction<'_>,
    list_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1",
        &[&list_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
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

/// Apply one reader's personal `skipped` choices to their participation
/// after an authored rebuild preserved the previous flags.
pub(crate) async fn apply_personal_skipped(
    tx: &Transaction<'_>,
    list_id: i32,
    intents: &BTreeMap<i32, bool>,
) -> Result<(), ApiError> {
    if intents.is_empty() {
        return Ok(());
    }
    let issue_ids: Vec<i32> = intents.keys().copied().collect();
    let skipped: Vec<bool> = intents.values().copied().collect();
    tx.execute(
        "UPDATE custom_cbl_entries e SET skipped = v.skipped \
         FROM unnest($2::int[], $3::bool[]) AS v(issue_id, skipped) \
         WHERE e.list_id = $1 AND e.issue_id = v.issue_id",
        &[&list_id, &issue_ids, &skipped],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Propagate the definition's current authored rows into every adopter's
/// participation, in deterministic reader order, inside the caller's
/// transaction. Each affected reader is graph-preflighted after their
/// rebuild, so a cycle-forming edit aborts the whole transaction before
/// commit. Personal skipped/overlap state is preserved by the rebuild;
/// `personal_skipped_for` additionally applies the editing reader's own
/// newly-chosen skips to their participation only.
pub(crate) async fn propagate_definition_in_tx(
    tx: &Transaction<'_>,
    definition_id: i32,
    snapshot: &DefinitionSnapshot,
    personal_skipped_for: Option<(i32, i32, &BTreeMap<i32, bool>)>,
) -> Result<i32, ApiError> {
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
        lock_reader(tx, adopter_user_id).await?;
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
        rebuild_participation(tx, adopter_user_id, list_id, snapshot).await?;
        if let Some((skip_user_id, skip_list_id, intents)) = personal_skipped_for {
            if skip_user_id == adopter_user_id && skip_list_id == list_id {
                apply_personal_skipped(tx, list_id, intents).await?;
            }
        }
        graph_preflight(tx, AuthenticatedUser::from_id(adopter_user_id)).await?;
        propagated += 1;
    }
    Ok(propagated)
}

/// Delete a shared definition that no reader adopts any more. The caller
/// holds the definition lock and has removed its own adoption first, so
/// retirement can never strand another reader.
pub(crate) async fn retire_definition_if_unadopted(
    tx: &Transaction<'_>,
    definition_id: i32,
) -> Result<bool, ApiError> {
    let row = tx
        .query_one(
            "SELECT count(*)::int FROM global_cbl_definition_adoptions WHERE definition_id = $1",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let remaining: i32 = row.get(0);
    if remaining > 0 {
        return Ok(false);
    }
    tx.execute(
        "DELETE FROM global_cbl_definitions WHERE id = $1",
        &[&definition_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(true)
}
