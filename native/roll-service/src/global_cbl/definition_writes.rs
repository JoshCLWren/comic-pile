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
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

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

pub(crate) async fn resolve_or_adopt_definition_id(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<i32, ApiError> {
    let adoption = tx
        .query_opt(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    if let Some(adoption) = adoption {
        return Ok(adoption.get(0));
    }
    adopt_existing_list_tx(tx, user_id, list_id).await
}

pub(crate) async fn resolve_authorized_definition_for_edit(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
) -> Result<(i32, String), ApiError> {
    let definition_id = resolve_or_adopt_definition_id(tx, user_id, list_id).await?;
    let def_row = tx
        .query_one(
            "SELECT authority_user_id, updated_at::text FROM global_cbl_definitions WHERE id = $1 FOR UPDATE",
            &[&definition_id],
        )
        .await
        .map_err(db::query_error)?;
    let authority_user_id: i32 = def_row.get(0);
    let definition_revision: String = def_row.get(1);
    if authority_user_id != user_id {
        return Err(ApiError::Forbidden(
            "Only the definition authority may edit this definition".to_string(),
        ));
    }
    Ok((definition_id, definition_revision))
}

pub(crate) fn stored_requirements(
    mode: &str,
    entries: &[crate::reading_list::ReadingListEntry],
) -> BTreeMap<i32, Vec<i32>> {
    let mut results = BTreeMap::new();
    let mut earlier = Vec::<i32>::new();
    let mut hold = BTreeSet::<i32>::new();
    for entry in entries {
        if entry.skipped {
            continue;
        }
        let mut sources = hold.clone();
        if mode == "strict" || entry.gate == "hold" {
            sources.extend(&earlier);
        }
        if entry.gate == "after_previous" {
            if let Some(last) = earlier.last() {
                sources.insert(*last);
            }
        }
        results.insert(
            entry.issue_id,
            earlier
                .iter()
                .copied()
                .filter(|id| sources.contains(id))
                .collect(),
        );
        earlier.push(entry.issue_id);
        if entry.gate == "hold" {
            hold.extend(&earlier);
        }
    }
    results
}

pub(crate) fn predecessor_changes(
    before: &BTreeMap<i32, Vec<i32>>,
    after: &BTreeMap<i32, Vec<i32>>,
    labels: &BTreeMap<i32, String>,
) -> Vec<crate::reading_list::ReadingListPredecessorChange> {
    let ids: BTreeSet<i32> = before.keys().chain(after.keys()).copied().collect();
    ids.into_iter()
        .filter_map(|issue_id| {
            let old = before.get(&issue_id).cloned().unwrap_or_default();
            let new = after.get(&issue_id).cloned().unwrap_or_default();
            if old == new {
                return None;
            }
            let name = |id: &i32| {
                labels
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| format!("Issue #{id}"))
            };
            Some(crate::reading_list::ReadingListPredecessorChange {
                issue_id,
                issue_name: name(&issue_id),
                before_issue_names: old.iter().map(&name).collect(),
                after_issue_names: new.iter().map(&name).collect(),
                before_issue_ids: old,
                after_issue_ids: new,
            })
        })
        .collect()
}

pub(crate) fn confirmed_changes_match(
    actual: &[crate::reading_list::ReadingListPredecessorChange],
    confirmed: &[crate::reading_list::ReadingListPredecessorChange],
) -> bool {
    let key = |row: &crate::reading_list::ReadingListPredecessorChange| {
        let mut before = row.before_issue_ids.clone();
        let mut after = row.after_issue_ids.clone();
        before.sort();
        after.sort();
        (row.issue_id, before, after)
    };
    let mut left: Vec<_> = actual.iter().map(&key).collect();
    let mut right: Vec<_> = confirmed.iter().map(&key).collect();
    left.sort();
    right.sort();
    left == right
}

pub(crate) async fn adopt_source_for_undo_snapshot_tx(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    list_id: i32,
    snapshot: &tokio_postgres::Row,
    before: &serde_json::Value,
    issue_ids: &[i32],
) -> Result<(), ApiError> {
    let source_list_id: i32 = snapshot.get(3);
    let revision_sha: String = snapshot.get(4);
    let content_hash: String = snapshot.get(5);
    let before_name = before
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    ensure_source_definition_and_adopt_tx(
        tx,
        user_id,
        source_list_id,
        list_id,
        before_name,
        issue_ids,
        &revision_sha,
        &content_hash,
    )
    .await
}

pub(crate) use crate::global_cbl::source_definition_link::{
    adopt_existing_list_tx, ensure_source_definition_and_adopt_tx,
};
