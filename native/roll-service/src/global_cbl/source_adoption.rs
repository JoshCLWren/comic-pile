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
//! Identity is the catalog source and its authored entry sequence (#7111):
//! `source_list:<cbl_source_list_id>:<md5(ordered catalog entry identities)>`.
//! Entry identity is the catalog entry's external issue identity, falling
//! back to its stored series/issue/year tuple when no identity exists yet.
//! Reader mode, selected subset, exclusions, holds and progress belong to the
//! adoption and never enter the shared key, so every reader of one catalog
//! revision converges on one definition while personal adaptations stay on
//! their own list. Definition entries mirror catalog identities and never
//! carry a reader-local issue id; catalog entries without an external issue
//! identity become shared unresolved references instead.
//!
//! Linking happens lazily at adoption time: existing definitions and
//! adoptions are never re-pointed or backfilled, and a later catalog revision
//! creates a new definition without replacing the one an existing adopter
//! already holds. Personal selections, exclusions, overlap decisions and
//! order written by the adoption commit are never rebuilt or overwritten
//! here; the link records source provenance without making the template an
//! execution authority.

use crate::{db, global_cbl::unresolved_evidence, ApiError};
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
            "SELECT l.name, l.description, \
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
    let entry_count: i32 = header.get(2);
    if entry_count == 0 {
        // An empty personal list has nothing to adopt yet. Release append
        // backfill calls this before appending, so it stays unlinked then.
        return Ok(());
    }

    // Catalog identity: the authored source sequence alone decides the shared
    // definition. Reader mode, subset, exclusions, holds and progress are
    // personal adaptations and are deliberately absent from this fingerprint.
    // $1::int::text pins the parameter type to integer: a bare ::text would
    // make PostgreSQL infer TEXT and the i32 binding would fail client-side
    // serialization ("error serializing parameter 1").
    let key_row = tx
        .query_one(
            r#"
            WITH catalog_entries AS (
                SELECT
                    se."position",
                    se.id,
                    CASE
                        WHEN se.external_issue_identity_id IS NOT NULL THEN
                            'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id
                        ELSE
                            'catalog:' || se.series_name || '|' || se.issue_number || '|' ||
                            COALESCE(se.volume_year::text, '') || '|' ||
                            COALESCE(se.publication_year::text, '') || '|' ||
                            COALESCE(esi.external_id, '')
                    END AS comic
                FROM cbl_source_entries se
                LEFT JOIN external_identities ei ON ei.id = se.external_issue_identity_id
                LEFT JOIN external_identities esi ON esi.id = se.external_series_identity_id
                WHERE se.list_id = $1
            ),
            catalog_fingerprint AS (
                SELECT
                    COALESCE(
                        jsonb_agg(
                            jsonb_build_object('position', "position", 'comic', comic)
                            ORDER BY "position", id
                        ),
                        '[]'::jsonb
                    ) AS entries_json,
                    count(*)::int AS entry_count
                FROM catalog_entries
            )
            SELECT 'source_list:' || $1::int::text || ':' || md5(entries_json::text),
                   entry_count
            FROM catalog_fingerprint
            "#,
            &[&source_list_id],
        )
        .await
        .map_err(db::query_error)?;
    let definition_key: String = key_row.get(0);
    let catalog_entry_count: i32 = key_row.get(1);
    if catalog_entry_count == 0 {
        // Without catalog entries there is no authored sequence to mirror;
        // leave the list unlinked rather than create an empty definition.
        return Ok(());
    }

    // First equivalent adopter creates the definition; a concurrent
    // equivalent adoption by another reader observes the winner's row via
    // the definition_key unique index instead of duplicating it.
    //
    // Serialize on the definition key: two concurrent adopters can compute the
    // same key and race the unique index. Without this lock Postgres can report
    // a deadlock/unique conflict between the speculative inserts, which surfaces
    // as an unexpected adoption failure.
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext('global_cbl_definition_key'), hashtext($1))",
        &[&definition_key],
    )
    .await
    .map_err(db::query_error)?;
    let created = tx
        .query_opt(
            // The template default is deterministic: a catalog reading order
            // is a strict authored sequence, never the first adopter's mode.
            // A reader's own mode stays on their participation.
            "INSERT INTO global_cbl_definitions \
               (definition_key, name, description, mode, authority_user_id, \
                authority_custom_cbl_list_id, source_cbl_source_list_id, \
                source_revision_sha, source_content_hash, created_at, updated_at) \
             VALUES ($1, $2, $3, 'strict', $4, $5, $6, $7, $8, NOW(), NOW()) \
             ON CONFLICT (definition_key) DO NOTHING RETURNING id",
            &[
                &definition_key,
                &name,
                &description,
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
        // Entries mirror the catalog, never the creating reader's list: a
        // canonical external identity with no reader-local issue id. Only the
        // creator writes them; later equivalent adopters link unchanged.
        tx.execute(
            r#"INSERT INTO global_cbl_definition_entries
                 (definition_id, "position", issue_id, external_issue_identity_id,
                  gate, created_at)
               SELECT $2, se."position", NULL, se.external_issue_identity_id,
                      'none', NOW()
               FROM cbl_source_entries se
               WHERE se.list_id = $1
                 AND se.external_issue_identity_id IS NOT NULL
               ORDER BY se."position", se.id
               ON CONFLICT (definition_id, "position") DO NOTHING"#,
            &[&source_list_id, &definition_id],
        )
        .await
        .map_err(db::query_error)?;
        // Catalog entries that cannot be canonically resolved yet stay as
        // shared evidence instead of being dropped or attributed to one
        // reader's list. Dedupe matches the V12/V13 backfill evidence shape.
        let sql = format!(
            r#"WITH pending AS (
                 SELECT {next_id} AS id, se."position", se.external_series_identity_id,
                        se.series_name, se.issue_number, se.volume_year,
                        se.publication_year,
                        jsonb_build_object(
                            'source', 'cbl_source_entry',
                            'cbl_source_entry_id', se.id,
                            'cbl_source_list_id', se.list_id,
                            'reason', 'missing_external_issue_identity'
                        )::text AS evidence
                 FROM cbl_source_entries se
                 WHERE se.list_id = $1
                   AND se.external_issue_identity_id IS NULL
                   AND NOT EXISTS (
                       SELECT 1 FROM global_cbl_definition_unresolved_references ur
                       WHERE ur.definition_id = $2
                         AND ur."position" = se."position"
                         AND ur.series_name IS NOT DISTINCT FROM se.series_name
                         AND ur.issue_number IS NOT DISTINCT FROM se.issue_number
                         AND ur.external_series_identity_id IS NOT DISTINCT FROM se.external_series_identity_id
                   )
               ), inserted AS (
                 INSERT INTO global_cbl_definition_unresolved_references
                   (id, definition_id, custom_cbl_list_id, "position",
                    external_issue_identity_id, external_series_identity_id,
                    series_name, issue_number, volume_year, publication_year,
                    created_at)
                 SELECT id, $2, NULL, "position", NULL, external_series_identity_id,
                        series_name, issue_number, volume_year, publication_year, NOW()
                 FROM pending
                 RETURNING id
               )
               SELECT pending.id, pending.evidence
               FROM pending JOIN inserted USING (id)"#,
            next_id = unresolved_evidence::NEXT_REFERENCE_ID,
        );
        let rows = tx
            .query(&sql, &[&source_list_id, &definition_id])
            .await
            .map_err(db::query_error)?;
        let ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
        let documents: Vec<String> = rows.iter().map(|row| row.get(1)).collect();
        unresolved_evidence::record(tx, &ids, &documents).await?;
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
