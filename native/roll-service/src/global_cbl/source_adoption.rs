//! Shared-definition integration for source-backed CBL adoption (#6509).
//!
//! The canonical adoption commit (`issue_identity::cbl_adoption_commit`)
//! materializes the caller's own Reading List from a shared catalog source.
//! This module links that participation list into the shared-definition
//! contract (#6202) inside the same transaction: the list gains a
//! `global_cbl_definition_adoptions` row for the definition its committed
//! entries identify, creating that definition on first adoption of an
//! equivalent list.
//!
//! Identity follows the V12/V13 backfill scheme exactly: a source-backed
//! definition is keyed by
//! `source_list:<cbl_source_list_id>:<md5(mode + canonical entry fingerprint)>`,
//! where entry identity is the confirmed ComicVine external identity (never
//! a reader-local issue id), falling back to issue number. Equivalent
//! selections by different readers therefore resolve to one definition,
//! while intentionally customized selections stay distinct definitions.
//! Personal selections, exclusions, overlap decisions and order written by
//! the adoption commit are never rebuilt or overwritten here; the link only
//! makes the list discoverable as a participation and eligible for trusted
//! authored-edit propagation. A list that already has an adoption row keeps
//! it: links are never silently re-pointed when a later explicit update
//! diverges from the definition it first adopted.

use crate::{db, ApiError};
use tokio_postgres::Transaction;

/// Link (or create) the shared definition for one committed adoption.
///
/// Runs inside the adoption transaction after the caller has written the
/// canonical list entries and the per-reader source link. Idempotent:
/// repeat commits and equivalent adoptions by other readers converge on
/// the same definition and adoption rows without duplicating definitions,
/// entries, source links, or adoptions. An empty committed list stays
/// unlinked until a later commit adds entries.
pub(crate) async fn integrate_shared_definition_adoption(
    tx: &Transaction<'_>,
    user_id: i32,
    source_list_id: i32,
    list_id: i32,
    source_revision_sha: &str,
    source_content_hash: &str,
) -> Result<(), ApiError> {
    let existing = tx
        .query_opt(
            "SELECT definition_id FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .map_err(db::query_error)?;
    if existing.is_some() {
        // Stable identity: an explicit update that diverges from the adopted
        // definition is a personal adaptation, never a silent re-point.
        return Ok(());
    }

    let header = tx
        .query_opt(
            "SELECT l.name, l.description, l.mode, \
                    (SELECT count(*)::int FROM custom_cbl_entries e WHERE e.list_id = l.id) \
             FROM custom_cbl_lists l WHERE l.id = $1 AND l.user_id = $2",
            &[&list_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(header) = header else {
        return Err(ApiError::Internal(
            "adoption list disappeared inside its own transaction".to_string(),
        ));
    };
    // The definition name column is varchar(200); a longer personal list
    // name must never fail the adoption it rides along with.
    let name: String = header.get::<_, String>(0).chars().take(200).collect();
    let description: Option<String> = header.get(1);
    let mode: String = header.get(2);
    let entry_count: i32 = header.get(3);
    if entry_count == 0 {
        return Ok(());
    }

    // $2::int::text pins the parameter type to integer: a bare ::text would
    // make PostgreSQL infer TEXT and the i32 binding would fail client-side
    // serialization ("error serializing parameter 1").
    let key_row = tx
        .query_one(
            r#"
            WITH entry_fingerprints AS (
                SELECT
                    jsonb_agg(
                        jsonb_build_object(
                            'position', e."position",
                            'comic', COALESCE(
                                'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id,
                                'issue:' || i.issue_number
                            ),
                            'is_checkpoint', e.is_checkpoint,
                            'checkpoint_target_issue_identities', COALESCE((
                                SELECT jsonb_agg(
                                    COALESCE(
                                        'identity:' || target_identity.provider || ':' || target_identity.entity_type || ':' || target_identity.external_id,
                                        'issue:' || target_issue.issue_number
                                    ) ORDER BY target.ordinality
                                )
                                FROM jsonb_array_elements_text(e.checkpoint_target_issue_ids::jsonb)
                                    WITH ORDINALITY AS target(raw, ordinality)
                                JOIN issues target_issue
                                  ON target_issue.id =
                                     CASE WHEN target.raw ~ '^[0-9]+$' THEN target.raw::integer END
                                LEFT JOIN LATERAL (
                                    SELECT candidate.provider, candidate.entity_type, candidate.external_id
                                    FROM issue_external_identity_mappings target_mapping
                                    JOIN external_identities candidate
                                      ON candidate.id = target_mapping.external_identity_id
                                    WHERE target_mapping.issue_id = target_issue.id
                                      AND target_mapping.status = 'confirmed'
                                      AND candidate.provider = 'comicvine'
                                      AND candidate.entity_type = 'issue'
                                    ORDER BY target_mapping.id
                                    LIMIT 1
                                ) target_identity ON TRUE
                            ), '[]'::jsonb),
                            'gate', e.gate
                        ) ORDER BY e."position", e.id
                    ) AS entries_json
                FROM custom_cbl_entries e
                JOIN issues i ON i.id = e.issue_id
                LEFT JOIN LATERAL (
                    SELECT candidate.provider, candidate.entity_type, candidate.external_id
                    FROM issue_external_identity_mappings m
                    JOIN external_identities candidate ON candidate.id = m.external_identity_id
                    WHERE m.issue_id = e.issue_id
                      AND m.status = 'confirmed'
                      AND candidate.provider = 'comicvine'
                      AND candidate.entity_type = 'issue'
                    ORDER BY m.id
                    LIMIT 1
                ) ei ON TRUE
                WHERE e.list_id = $1
                GROUP BY e.list_id
            )
            SELECT 'source_list:' || $2::int::text || ':' || md5(
                jsonb_build_object(
                    'mode', $3::text,
                    'entries', COALESCE((SELECT entries_json FROM entry_fingerprints), '[]'::jsonb)
                )::text
            )
            "#,
            &[&list_id, &source_list_id, &mode],
        )
        .await
        .map_err(db::query_error)?;
    let definition_key: String = key_row.get(0);

    // First equivalent adopter creates the definition; a concurrent
    // equivalent adoption by another reader observes the winner's row via
    // the definition_key unique index instead of duplicating it.
    let created = tx
        .query_opt(
            "INSERT INTO global_cbl_definitions \
               (definition_key, name, description, mode, authority_user_id, \
                authority_custom_cbl_list_id, source_cbl_source_list_id, \
                source_revision_sha, source_content_hash, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, NOW(), NOW()) \
             ON CONFLICT (definition_key) DO NOTHING RETURNING id",
            &[
                &definition_key,
                &name,
                &description,
                &mode,
                &user_id,
                &list_id,
                &source_list_id,
                &source_revision_sha,
                &source_content_hash,
            ],
        )
        .await
        .map_err(db::query_error)?;
    let (definition_id, created_here) = match created {
        Some(row) => (row.get::<_, i32>(0), true),
        None => {
            let row = tx
                .query_one(
                    "SELECT id FROM global_cbl_definitions WHERE definition_key = $1",
                    &[&definition_key],
                )
                .await
                .map_err(db::query_error)?;
            (row.get::<_, i32>(0), false)
        }
    };

    if created_here {
        // Authored entries mirror the creating authority list, with the
        // canonical external identity preferred over the authority-local
        // issue reference (the V12 backfill rule). Only the creator writes
        // entries; later equivalent adopters link to them unchanged.
        tx.execute(
            r#"INSERT INTO global_cbl_definition_entries
                 (definition_id, "position", issue_id, external_issue_identity_id,
                  is_checkpoint, checkpoint_target_issue_ids, gate, created_at)
               SELECT $2, e."position", e.issue_id,
                      (
                          SELECT m.external_identity_id
                          FROM issue_external_identity_mappings m
                          JOIN external_identities ei ON ei.id = m.external_identity_id
                          WHERE m.issue_id = e.issue_id
                            AND m.status = 'confirmed'
                            AND ei.provider = 'comicvine'
                            AND ei.entity_type = 'issue'
                          ORDER BY m.id
                          LIMIT 1
                      ),
                      e.is_checkpoint, e.checkpoint_target_issue_ids, e.gate, NOW()
               FROM custom_cbl_entries e
               WHERE e.list_id = $1
               ON CONFLICT (definition_id, "position") DO NOTHING"#,
            &[&list_id, &definition_id],
        )
        .await
        .map_err(db::query_error)?;
    }

    tx.execute(
        "INSERT INTO global_cbl_definition_source_links \
           (definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at) \
         VALUES ($1, $2, $3, $4, NOW()) \
         ON CONFLICT (definition_id, cbl_source_list_id) DO NOTHING",
        &[
            &definition_id,
            &source_list_id,
            &source_revision_sha,
            &source_content_hash,
        ],
    )
    .await
    .map_err(db::query_error)?;

    let adoption = tx
        .query_opt(
            "INSERT INTO global_cbl_definition_adoptions \
               (definition_id, user_id, custom_cbl_list_id, adopted_at) \
             VALUES ($1, $2, $3, NOW()) \
             ON CONFLICT (custom_cbl_list_id) DO NOTHING RETURNING id",
            &[&definition_id, &user_id, &list_id],
        )
        .await
        .map_err(db::query_error)?;
    if adoption.is_none() {
        // The per-reader lock makes this unreachable for same-reader races;
        // verify rather than silently accept a foreign link.
        let linked: i32 = tx
            .query_one(
                "SELECT definition_id FROM global_cbl_definition_adoptions \
                 WHERE custom_cbl_list_id = $1",
                &[&list_id],
            )
            .await
            .map_err(db::query_error)?
            .get(0);
        if linked != definition_id {
            return Err(ApiError::Internal(
                "adoption list is already linked to a different shared definition".to_string(),
            ));
        }
    }
    Ok(())
}
