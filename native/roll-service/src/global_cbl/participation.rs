//! Personal participation materialization for global CBL definitions.
//!
//! Authored entries live once in `global_cbl_entries`. A reader's participation
//! list only ever receives issues the reader owns: `identity_key` is resolved
//! through the reader's own confirmed identity mapping, or for a legacy
//! `issue:<id>` key through an issue the reader owns. Entries that cannot be
//! resolved are recorded as durable reader-specific pending references, never
//! as a fallback to the author's issue. Personal columns such as `skipped` are
//! initialized to false and preserved across shared edits.

use crate::{db, ApiError};

/// Insert the reader's resolved entries and record unresolved authored
/// positions as durable pending references. Personal state (`skipped`) starts
/// false for every fresh participation row.
pub(crate) async fn fill_participation_entries(
    tx: &deadpool_postgres::Transaction<'_>,
    global_list_id: i64,
    legacy_list_id: i32,
    reader_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM custom_cbl_entries WHERE list_id=$1",
        &[&legacy_list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM global_cbl_reader_pending_entries
         WHERE user_id=$1 AND global_list_id=$2",
        &[&reader_id, &global_list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "INSERT INTO custom_cbl_entries
            (list_id, issue_id, position, created_at, is_checkpoint,
             checkpoint_target_issue_ids, gate, skipped)
         SELECT $2, resolved.issue_id, ge.position, NOW(), ge.is_checkpoint,
                COALESCE(targets.issue_ids, '[]'::json), ge.gate, false
         FROM global_cbl_entries ge
         JOIN LATERAL (
             SELECT i.id AS issue_id
             FROM issues i
             JOIN threads t ON t.id=i.thread_id AND t.user_id=$3
             WHERE (ge.canonical_identity_id IS NOT NULL AND EXISTS (
                        SELECT 1 FROM issue_external_identity_mappings m
                        WHERE m.issue_id=i.id
                          AND m.external_identity_id=ge.canonical_identity_id
                          AND m.status='confirmed'))
                OR (ge.canonical_identity_id IS NULL AND i.id=ge.legacy_issue_id)
             ORDER BY i.id LIMIT 1
         ) resolved ON true
         LEFT JOIN LATERAL (
             SELECT json_agg(target_issue.issue_id ORDER BY target_key.ord)::json AS issue_ids
             FROM jsonb_array_elements_text(ge.checkpoint_target_keys)
                  WITH ORDINALITY AS target_key(identity, ord)
             JOIN global_cbl_entries target
               ON target.global_list_id=ge.global_list_id
              AND target.identity_key=target_key.identity
             JOIN LATERAL (
                 SELECT i.id AS issue_id
                 FROM issues i
                 JOIN threads t ON t.id=i.thread_id AND t.user_id=$3
                 WHERE (target.canonical_identity_id IS NOT NULL AND EXISTS (
                            SELECT 1 FROM issue_external_identity_mappings m
                            WHERE m.issue_id=i.id
                              AND m.external_identity_id=target.canonical_identity_id
                              AND m.status='confirmed'))
                    OR (target.canonical_identity_id IS NULL AND i.id=target.legacy_issue_id)
                 ORDER BY i.id LIMIT 1
             ) target_issue ON true
         ) targets ON true
         WHERE ge.global_list_id=$1",
        &[&global_list_id, &legacy_list_id, &reader_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "INSERT INTO global_cbl_reader_pending_entries
            (user_id, global_list_id, position, identity_key, created_at)
         SELECT $2, ge.global_list_id, ge.position, ge.identity_key, NOW()
         FROM global_cbl_entries ge
         WHERE ge.global_list_id=$1
           AND NOT EXISTS (
               SELECT 1
               FROM issues i
               JOIN threads t ON t.id=i.thread_id AND t.user_id=$2
               WHERE (ge.canonical_identity_id IS NOT NULL AND EXISTS (
                          SELECT 1 FROM issue_external_identity_mappings m
                          WHERE m.issue_id=i.id
                            AND m.external_identity_id=ge.canonical_identity_id
                            AND m.status='confirmed'))
                  OR (ge.canonical_identity_id IS NULL AND i.id=ge.legacy_issue_id)
           )
         ON CONFLICT (user_id, global_list_id, position)
         DO UPDATE SET identity_key=EXCLUDED.identity_key, created_at=EXCLUDED.created_at",
        &[&global_list_id, &reader_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Participation lists materialized for a global CBL adoption are not
/// independently authored. Mutate the global definition or remove the adoption.
pub(crate) async fn reject_adopted_participation_list(
    conn: &impl tokio_postgres::GenericClient,
    user_id: i32,
    list_id: i32,
) -> Result<(), ApiError> {
    let adopted = conn
        .query_opt(
            "SELECT 1 FROM global_cbl_adoptions WHERE legacy_list_id=$1 AND user_id=$2",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    if adopted.is_some() {
        return Err(ApiError::Conflict(
            "This Reading List is a personal participation list for a global CBL definition; edit the shared definition or remove the adoption instead.".to_string(),
        ));
    }
    Ok(())
}

/// Propagate an authored edit into every adopter's participation list.
///
/// The three statements are set-based and never touch reader-owned columns such
/// as `skipped` (personal hold). Stale positions are removed, existing authored
/// columns are updated in place, missing positions are inserted, and unresolved
/// references move to the durable pending table.
pub(crate) async fn propagate_authored_entries(
    tx: &deadpool_postgres::Transaction<'_>,
    global_list_id: i64,
) -> Result<(), ApiError> {
    // Rewrite each adopter's participation rows in one set-based statement.
    // Delete-then-insert avoids intermediate unique swaps (two authored entries
    // can exchange the reader's issues), while `skipped` is carried across by
    // position so a personal hold survives every shared edit.
    tx.execute(
        "WITH resolved AS (
             SELECT a.legacy_list_id AS list_id, ge.position, resolved.issue_id,
                    ge.is_checkpoint,
                    COALESCE(targets.issue_ids, '[]'::json) AS checkpoint_target_issue_ids,
                    ge.gate
             FROM global_cbl_entries ge
             JOIN global_cbl_adoptions a ON a.global_list_id=ge.global_list_id
             JOIN LATERAL (
                 SELECT i.id AS issue_id
                 FROM issues i
                 JOIN threads t ON t.id=i.thread_id AND t.user_id=a.user_id
                 WHERE (ge.canonical_identity_id IS NOT NULL AND EXISTS (
                            SELECT 1 FROM issue_external_identity_mappings m
                            WHERE m.issue_id=i.id
                              AND m.external_identity_id=ge.canonical_identity_id
                              AND m.status='confirmed'))
                     OR (ge.canonical_identity_id IS NULL AND i.id=ge.legacy_issue_id)
                 ORDER BY i.id LIMIT 1
             ) resolved ON true
             LEFT JOIN LATERAL (
                 SELECT json_agg(target_issue.issue_id ORDER BY target_key.ord)::json AS issue_ids
                 FROM jsonb_array_elements_text(ge.checkpoint_target_keys)
                      WITH ORDINALITY AS target_key(identity, ord)
                 JOIN global_cbl_entries target
                   ON target.global_list_id=ge.global_list_id
                  AND target.identity_key=target_key.identity
                 JOIN LATERAL (
                     SELECT i.id AS issue_id
                     FROM issues i
                     JOIN threads t ON t.id=i.thread_id AND t.user_id=a.user_id
                     WHERE (target.canonical_identity_id IS NOT NULL AND EXISTS (
                                SELECT 1 FROM issue_external_identity_mappings m
                                WHERE m.issue_id=i.id
                                  AND m.external_identity_id=target.canonical_identity_id
                                  AND m.status='confirmed'))
                         OR (target.canonical_identity_id IS NULL AND i.id=target.legacy_issue_id)
                     ORDER BY i.id LIMIT 1
                 ) target_issue ON true
             ) targets ON true
             WHERE ge.global_list_id=$1 AND a.legacy_list_id IS NOT NULL
         ), removed AS (
             DELETE FROM custom_cbl_entries e
             USING global_cbl_adoptions a
             WHERE e.list_id=a.legacy_list_id AND a.global_list_id=$1
             RETURNING e.list_id, e.position, e.skipped
         )
         INSERT INTO custom_cbl_entries
             (list_id, issue_id, position, created_at, is_checkpoint,
              checkpoint_target_issue_ids, gate, skipped)
         SELECT resolved.list_id, resolved.issue_id, resolved.position, NOW(),
                resolved.is_checkpoint, resolved.checkpoint_target_issue_ids,
                resolved.gate, COALESCE(removed.skipped, false)
         FROM resolved
         LEFT JOIN removed
           ON removed.list_id=resolved.list_id AND removed.position=resolved.position",
        &[&global_list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "DELETE FROM global_cbl_reader_pending_entries p
         USING global_cbl_adoptions a
         WHERE p.user_id=a.user_id
           AND p.global_list_id=a.global_list_id
           AND a.global_list_id=$1",
        &[&global_list_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "INSERT INTO global_cbl_reader_pending_entries
            (user_id, global_list_id, position, identity_key, created_at)
         SELECT a.user_id, ge.global_list_id, ge.position, ge.identity_key, NOW()
         FROM global_cbl_entries ge
         JOIN global_cbl_adoptions a ON a.global_list_id=ge.global_list_id
         WHERE ge.global_list_id=$1
           AND NOT EXISTS (
               SELECT 1
               FROM issues i
               JOIN threads t ON t.id=i.thread_id AND t.user_id=a.user_id
               WHERE (ge.canonical_identity_id IS NOT NULL AND EXISTS (
                          SELECT 1 FROM issue_external_identity_mappings m
                          WHERE m.issue_id=i.id
                            AND m.external_identity_id=ge.canonical_identity_id
                            AND m.status='confirmed'))
                  OR (ge.canonical_identity_id IS NULL AND i.id=ge.legacy_issue_id)
           )
         ON CONFLICT DO NOTHING",
        &[&global_list_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}
