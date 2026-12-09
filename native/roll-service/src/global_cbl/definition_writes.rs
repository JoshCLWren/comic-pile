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

pub(crate) use crate::global_cbl::source_definition::{
    lock_source_definition_if_present, resolve_or_create_source_definition,
};

/// A definition linked to one participation list, as peeked without locks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinkedDefinitionPeek {
    pub definition_id: i32,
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
            "SELECT a.definition_id \
             FROM global_cbl_definition_adoptions a \
             WHERE a.custom_cbl_list_id = $1 AND a.user_id = $2",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| LinkedDefinitionPeek {
        definition_id: row.get(0),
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
