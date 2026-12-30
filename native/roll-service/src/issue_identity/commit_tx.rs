use super::*;

// Both helpers exist only for this commit path, so they are declared here
// rather than in the parent module's already-capped declaration block.
#[path = "commit_receipt.rs"]
mod commit_receipt;
#[path = "source_link_decisions.rs"]
mod source_link_decisions;

use commit_receipt::{replay_cbl_adoption_receipt, store_cbl_adoption_receipt};
use source_link_decisions::{
    commit_source_link, parse_json_text, SourceLinkCommit, SourceLinkWriteError,
};

pub(super) async fn do_cbl_adoption_commit(
    state: &Arc<AppState>,
    auth: AuthenticatedUser,
    list_id: i32,
    request: CblAdoptionCommitRequest,
) -> Result<(StatusCode, CblAdoptionCommitResponseWire), CommitErr> {
    let user_id = auth.id();
    let mut client = checkout(state).await.map_err(CommitErr::Db)?;
    let tx = client.build_transaction().start().await.map_err(|e| {
        if crate::db::is_transport_failure(&e) {
            CommitErr::Db(ApiError::database_unavailable())
        } else {
            CommitErr::Unexpected(e.to_string())
        }
    })?;

    crate::queue::lock_queue(&tx, user_id)
        .await
        .map_err(CommitErr::Db)?;
    // Lock reader row (Python lock_reader): serialize list writes per reader.
    tx.run_execute("SELECT 1 FROM users WHERE id = $1 FOR UPDATE", &[&user_id])
        .await
        .map_err(|e| {
            if crate::db::is_transport_failure(&e) {
                CommitErr::Db(ApiError::database_unavailable())
            } else {
                CommitErr::Unexpected(format!("lock reader: {e}"))
            }
        })?;

    let list_row = tx.run_query_opt(
        "SELECT csl.id, cs.repository, csl.source_path, csl.content_hash, csl.revision_sha, csl.name, csl.active
         FROM cbl_source_lists csl JOIN cbl_sources cs ON cs.id = csl.source_id WHERE csl.id = $1",
        &[&list_id]
    ).await.map_err(|e| if crate::db::is_transport_failure(&e) { CommitErr::Db(ApiError::database_unavailable()) } else { CommitErr::Unexpected(format!("list lookup: {e}")) })?
        .ok_or_else(|| CommitErr::Adoption("CBL source list not found".to_string()))?;
    let active: bool = list_row.get(6);
    let source_repository: String = list_row.get(1);
    let source_path: String = list_row.get(2);
    let content_hash: String = list_row.get(3);
    let revision_sha: String = list_row.get(4);
    let list_name: String = list_row.get(5);

    // #7110: an exact replay of a request that already committed must return
    // its durable receipt even when the shared source advanced or was
    // deactivated after the commit. The fingerprint binds the frozen content
    // hash, revision, choices, list version and idempotency key, so only the
    // identical request replays; every fresh or changed payload still falls
    // through to the active, stale-fingerprint and already-adopted refusals
    // below without writing. Checking the receipt before those refusals is
    // what lets a lost response, recovered after the catalog syncs, navigate
    // to the one canonical list instead of reporting a false stale preview.
    let request_fingerprint = cbl_adoption_request_fingerprint(list_id, &request);
    if let Some(replayed) =
        replay_cbl_adoption_receipt(&tx, user_id, list_id, &request_fingerprint).await?
    {
        // Only locks and reads preceded this branch. The receipt is already
        // durable; closing this read transaction cannot invalidate it.
        drop(tx);
        let status = if request.list_version.is_some() {
            StatusCode::OK
        } else {
            StatusCode::CREATED
        };
        return Ok((status, replayed));
    }

    if !active {
        return Err(CommitErr::Adoption(
            "CBL source list is not active".to_string(),
        ));
    }
    if content_hash != request.content_hash {
        return Err(CommitErr::Stale(format!(
            "Source fingerprint mismatch: expected {content_hash}, got {}",
            request.content_hash
        )));
    }
    if revision_sha != request.revision_sha {
        return Err(CommitErr::Stale(format!(
            "Revision mismatch: expected {revision_sha}, got {}",
            request.revision_sha
        )));
    }

    // Serialize concurrent adoptions of the same source list. Two readers can
    // adopt the same source at once and deadlock on shared catalog rows and
    // definition integration; per-reader queue/user locks do not cover the
    // shared source. Replay returns above, so a retried request never blocks.
    tx.run_query_one(
        "SELECT pg_advisory_xact_lock(hashtext('cbl_source_adoption_list'), $1)",
        &[&list_id],
    )
    .await
    .map_err(|e| {
        if crate::db::is_transport_failure(&e) {
            CommitErr::Db(ApiError::database_unavailable())
        } else {
            CommitErr::Unexpected(format!("lock source adoption: {e}"))
        }
    })?;

    // #6634: an exact retry above still replays its receipt, but a plain
    // *new* add for a source this reader already has must fail before any
    // write. The durable source link is the duplicate test, and it is the only
    // identity: a second Add must never silently reuse or re-point the list.
    // An explicit update carries the version of the list it is updating and
    // stays an upsert.
    if request.list_version.is_none() {
        let already_adopted = source_already_adopted_tx(&tx, user_id, list_id)
            .await
            .map_err(|e| {
                if e.is_database_unavailable() {
                    CommitErr::Db(e)
                } else {
                    CommitErr::Unexpected(e.to_string())
                }
            })?;
        if already_adopted {
            return Err(CommitErr::AlreadyAdopted(
                "You already have this source in a Reading List. Open that list to update it."
                    .to_string(),
            ));
        }
    }

    let (entry_decisions_raw, series_decisions_raw, series_overrides_raw) =
        normalize_decisions(&request);
    // Convert validated decisions to include/exclude booleans (Python SourceBackedDecision).
    let entry_bool: std::collections::HashMap<String, bool> = entry_decisions_raw
        .iter()
        .map(|(k, v)| (k.to_string(), v == "include"))
        .collect();
    let series_bool: std::collections::HashMap<String, bool> = series_decisions_raw
        .iter()
        .map(|(k, v)| (k.clone(), v == "include"))
        .collect();
    let override_bool: std::collections::HashMap<String, bool> = series_overrides_raw
        .iter()
        .map(|(k, v)| (k.to_string(), v == "include"))
        .collect();

    let list_meta = CblListMeta {
        id: list_id,
        source_repository: source_repository.clone(),
        source_path: source_path.clone(),
        content_hash: content_hash.clone(),
        revision_sha: revision_sha.clone(),
        name: list_name.clone(),
        declared_issue_count: None,
    };
    // Reconcile against the transactional view of the source list.
    let report_entries = reconcile_entries_for_adoption(&tx, user_id, &list_meta)
        .await
        .map_err(|e| {
            if e.is_database_unavailable() {
                CommitErr::Db(e)
            } else {
                CommitErr::Unexpected(e.to_string())
            }
        })?;
    let planned = calculate_adoption_plan_entries(&report_entries, &series_bool, &entry_bool); // series_overrides applied during materialization

    // #4022: the canonical Reading List is keyed by reader + stable source
    // identity. `custom_cbl_source_links` owns that identity, so neither a
    // display name nor any legacy Plan decides which list is updated:
    // same-name sources and other readers can never collide.
    let mut overlap_decisions = request
        .overlap_decisions
        .clone()
        .unwrap_or_else(|| serde_json::json!([]));
    let (canonical_list_id, current_version, previous_selections, canonical_name, created) = {
        let link = tx
            .run_query_opt(
                concat!(
                    "SELECT sl.custom_cbl_list_id, sl.list_version, ",
                    include_str!("../source_link_selections_text.sql"),
                    ", l.name, ",
                    include_str!("../source_link_overlap_text.sql"),
                    "
                 FROM custom_cbl_source_links sl
                 JOIN custom_cbl_lists l ON l.id = sl.custom_cbl_list_id AND l.user_id = sl.user_id
                 WHERE sl.user_id = $1 AND sl.cbl_source_list_id = $2
                 FOR UPDATE OF sl"
                ),
                &[&user_id, &list_id],
            )
            .await
            .map_err(|e| {
                if crate::db::is_transport_failure(&e) {
                    CommitErr::Db(ApiError::database_unavailable())
                } else {
                    CommitErr::Unexpected(format!("lookup adoption source link: {e}"))
                }
            })?;
        if let Some(row) = link {
            let linked_list_id: i32 = row.get(0);
            let version: i32 = row.get(1);
            let selections: Option<JsonValue> = parse_json_text(row.get(2));
            let name: String = row.get(3);
            if let Some(expected) = request.list_version {
                if expected != version {
                    // Return before any write: dropping the transaction rolls
                    // back the reader lock and leaves no partial rows.
                    return Err(CommitErr::Stale(format!(
                        "Reading List version mismatch: expected {expected}, current {version}"
                    )));
                }
            }
            // Source answers are opaque preview IDs, not executable volume
            // mappings. Preserve the prior receipt choices; never claim to
            // install new answers over a reader's explicit personal rules.
            let saved: Option<JsonValue> = parse_json_text(row.get(4));
            if overlap_decisions != serde_json::json!([])
                && saved.as_ref() != Some(&overlap_decisions)
            {
                return Err(CommitErr::Adoption(
                    "Review overlapping series on your saved Reading List before updating this source.".into(),
                ));
            }
            if let Some(saved) = saved {
                overlap_decisions = saved;
            }
            (linked_list_id, version, selections, name, false)
        } else {
            if request.list_version.is_some() {
                return Err(CommitErr::Stale(
                    "This Reading List no longer exists. Review the source again before adding it."
                        .into(),
                ));
            }
            // Display name is not identity. A collision with another list (or
            // another reader's list of the same name) is harmless here.
            let display_name = if list_name.is_empty() {
                format!("CBL adoption for {source_path}")
            } else {
                list_name.clone()
            };
            // The reader's default seeds new lists only. Linked updates above
            // retain the persisted personal mode regardless of later preferences.
            let mode = crate::preferences::default_reading_list_mode(&tx, user_id)
                .await
                .map_err(CommitErr::Db)?;
            let row = tx
                .run_query_one(
                    "INSERT INTO custom_cbl_lists (user_id, name, description, mode, created_at, updated_at)
                     VALUES ($1, $2, NULL, $3, NOW(), NOW())
                     RETURNING id",
                    &[&user_id, &display_name, &mode],
                )
                .await
                .map_err(|e| {
                    if crate::db::is_transport_failure(&e) {
                        CommitErr::Db(ApiError::database_unavailable())
                    } else {
                        CommitErr::Unexpected(format!("create reading list: {e}"))
                    }
                })?;
            (row.get::<_, i32>(0), 0, None, display_name, true)
        }
    };
    let list_version = current_version.checked_add(1).ok_or_else(|| {
        CommitErr::Unexpected("canonical Reading List version overflow".to_string())
    })?;
    // A new list's INSERT already set this transaction's NOW(). Refresh
    // the optimistic token only for an existing list.
    if !created {
        tx.run_execute(
            "UPDATE custom_cbl_lists SET updated_at = NOW() WHERE id = $1 AND user_id = $2",
            &[&canonical_list_id, &user_id],
        )
        .await
        .map_err(|e| {
            if crate::db::is_transport_failure(&e) {
                CommitErr::Db(ApiError::database_unavailable())
            } else {
                CommitErr::Unexpected(format!("update reading list: {e}"))
            }
        })?;
    }

    // The source link is the durable identity and carries the last adopted
    // issue set, so exclusions reconcile against this source's own history
    // without consulting a legacy Plan.
    let mut previous_source_issue_ids: Vec<i32> = previous_selections
        .as_ref()
        .and_then(|value| value.get("adopted_issue_ids"))
        .and_then(|value| value.as_array())
        .map(|values| {
            values
                .iter()
                .filter_map(|value| i32::try_from(value.as_i64()?).ok())
                .collect()
        })
        .unwrap_or_default();
    previous_source_issue_ids.sort_unstable();
    previous_source_issue_ids.dedup();

    // Materialize the planned entries (creating missing issues and threads as
    // needed) and derive this source's committed issue set. Legacy Plan nodes
    // are neither read nor written.
    let materialized = materialize_adoption_entries_tx(
        &tx,
        &AdoptionMaterializeCtx {
            user_id,
            planned: &planned,
            series_overrides: &override_bool,
            previous_source_issue_ids: &previous_source_issue_ids,
        },
    )
    .await?;

    // A single source can resolve several positions to the same canonical
    // issue. Deduplicate while keeping source order so the set-based insert
    // respects the (list_id, issue_id) unique constraint (#5523).
    let mut seen_adopted = std::collections::HashSet::new();
    let adopted_issue_ids: Vec<i32> = materialized
        .adopted_issue_ids
        .into_iter()
        .filter(|issue_id| seen_adopted.insert(*issue_id))
        .collect();

    // Reconcile this source's list entries to the newly committed adopted set
    // inside the same transaction. An issue included by an earlier commit but
    // excluded now must not survive in the list or its reader/Queue projections.
    // Removal is scoped to issues this source previously adopted, so manually
    // added entries or entries from other sources remain.
    let mut membership_changed = false;
    if !previous_source_issue_ids.is_empty() {
        membership_changed =
            tx.run_execute(
                "DELETE FROM custom_cbl_entries e
             USING custom_cbl_lists l
             WHERE e.list_id = l.id
               AND l.user_id = $1 AND e.list_id = $2
               AND e.issue_id = ANY($3::int[])
               AND e.issue_id <> ALL($4::int[])",
                &[
                    &user_id,
                    &canonical_list_id,
                    &previous_source_issue_ids,
                    &adopted_issue_ids,
                ],
            )
            .await
            .map_err(|e| {
                if crate::db::is_transport_failure(&e) {
                    CommitErr::Db(ApiError::database_unavailable())
                } else {
                    CommitErr::Unexpected(format!("reconcile reading list entries: {e}"))
                }
            })? != 0;
    }

    // Insert the missing entries with one set-based statement rather than one
    // round trip per issue (the Alpha Flight source has 228 entries). Positions
    // are derived in SQL from the list's current maximum, with an explicit -1
    // floor for an empty list, so there is no unchecked i32 + 1 in Rust. Rank
    // only the missing rows so retained entries do not leave gaps. The NOT
    // EXISTS guard keeps repeated commits idempotent (#5523).
    if !adopted_issue_ids.is_empty() {
        membership_changed |=
            tx.run_execute(
                r#"
            INSERT INTO custom_cbl_entries
              (list_id, issue_id, position, created_at, gate, skipped)
            SELECT $1, missing.issue_id,
                   (COALESCE(base.max_position, -1) + missing.ord)::int,
                   NOW(), 'none', false
            FROM (
                SELECT ids.issue_id,
                       ROW_NUMBER() OVER (ORDER BY ids.ord) AS ord
                FROM unnest($2::int[]) WITH ORDINALITY AS ids(issue_id, ord)
                WHERE NOT EXISTS (
                    SELECT 1 FROM custom_cbl_entries existing
                    WHERE existing.list_id = $1 AND existing.issue_id = ids.issue_id
                )
            ) AS missing
            CROSS JOIN (
                SELECT MAX(position) AS max_position
                FROM custom_cbl_entries WHERE list_id = $1
            ) AS base
            "#,
                &[&canonical_list_id, &adopted_issue_ids],
            )
            .await
            .map_err(|e| {
                if crate::db::is_transport_failure(&e) {
                    CommitErr::Db(ApiError::database_unavailable())
                } else {
                    CommitErr::Unexpected(format!("insert reading list entries: {e}"))
                }
            })? != 0;
    }

    // Persist the committed source identity, checkbox decisions and approved
    // overlap decisions in the same transaction as the list entries. This is
    // the state a reopened list restores; uncommitted UI selections never
    // reach the database. The helper dual-writes the typed rows (the only read
    // path) and keeps the JSON columns complete until their drop step (#7661).
    let created_artifacts = materialized
        .created_artifacts
        .accumulate(previous_selections.as_ref());
    let (selections, linked_list_id) = commit_source_link(
        &tx,
        &SourceLinkCommit {
            user_id,
            list_id,
            canonical_list_id,
            revision_sha: &revision_sha,
            content_hash: &content_hash,
            list_version,
            entry_decisions: &entry_decisions_raw,
            series_decisions: &series_decisions_raw,
            series_overrides: &series_overrides_raw,
            adopted_issue_ids: &adopted_issue_ids,
            created_artifacts: &created_artifacts,
            overlap_decisions: &overlap_decisions,
        },
    )
    .await
    .map_err(|error| match error {
        SourceLinkWriteError::Overlap(message) => CommitErr::Adoption(message),
        SourceLinkWriteError::Db(e) => {
            if crate::db::is_transport_failure(&e) {
                CommitErr::Db(ApiError::database_unavailable())
            } else {
                CommitErr::Unexpected(format!("persist adoption source link: {e}"))
            }
        }
    })?;
    if linked_list_id != canonical_list_id {
        return Err(CommitErr::AlreadyAdopted(format!(
            "This source is already linked to Reading List {linked_list_id}."
        )));
    }

    // #6509 shared-definition integration: link this canonical list into the
    // shared definition contract in the same transaction. Equivalent
    // adoptions converge on one definition; the reader's committed
    // selections and entries above are left exactly as materialized.
    crate::global_cbl::source_adoption::integrate_shared_definition_adoption(
        &tx,
        user_id,
        list_id,
        canonical_list_id,
        &revision_sha,
        &content_hash,
    )
    .await
    .map_err(|e| {
        if e.is_database_unavailable() {
            CommitErr::Db(e)
        } else {
            CommitErr::Unexpected(e.to_string())
        }
    })?;

    // One bounded owner snapshot, only if the entry set changed. The reader
    // lock is held and a refusal rolls back the source link and membership
    // before there is any receipt. Exact replays return before this point.
    if membership_changed {
        crate::reading_list::graph_preflight(&tx, auth)
            .await
            .map_err(|error| match error {
                ApiError::Conflict(message) => CommitErr::GraphCycle(message),
                ApiError::Unprocessable(message) => CommitErr::Adoption(message),
                error => CommitErr::Db(error),
            })?;
    }

    let status = if request.list_version.is_some() {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let resp = CblAdoptionCommitResponseWire {
        custom_cbl_list_id: canonical_list_id,
        list_version,
        name: canonical_name,
        reused_positions: materialized.reused_positions,
        created_positions: materialized.created_positions,
        excluded_positions: materialized.excluded_positions,
        unresolved_positions: materialized.unresolved_positions,
        selections: Some(selections),
        overlap_decisions: Some(overlap_decisions),
    };
    store_cbl_adoption_receipt(
        &tx,
        user_id,
        list_id,
        canonical_list_id,
        &request_fingerprint,
        &resp,
    )
    .await?;
    tx.commit()
        .await
        .map_err(|e| adoption_commit_failure(e.as_db_error().map(|db| db.code().code())))?;
    Ok((status, resp))
}
