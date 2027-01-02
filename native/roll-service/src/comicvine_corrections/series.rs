//! Series identity reuse and canonical thread links for #6518.

use tokio_postgres::Transaction;

use super::{is_editor, lock_corrections, may_override, ApiError};
use crate::comicvine_global_identity as gid;
use crate::db;

fn lower_authority_denied() -> ApiError {
    ApiError::Forbidden(
        "A higher-authority editor owns this ComicVine identity decision".to_owned(),
    )
}

async fn ensure_series_identity(
    tx: &Transaction<'_>,
    comicvine_volume_id: i32,
) -> Result<(i32, String), ApiError> {
    let external_id = comicvine_volume_id.to_string();
    let external_url = format!("https://comicvine.gamespot.com/volume/4050-{comicvine_volume_id}/");
    let row = tx
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, $2, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET external_url = EXCLUDED.external_url \
             RETURNING id",
            &[&external_id, &external_url],
        )
        .await
        .map_err(db::query_error)?;
    Ok((row.get(0), external_id))
}

pub(super) async fn upsert_global_series_confirmed(
    tx: &Transaction<'_>,
    actor: i32,
    identity_id: i32,
    external_id: &str,
    evidence_source: &str,
) -> Result<i32, ApiError> {
    let identity_key = gid::comicvine_series_identity_key(external_id);
    if let Some(existing) = tx
        .query_opt(
            "SELECT decided_by_user_id FROM global_comicvine_series_mappings \
             WHERE identity_key = $1 FOR UPDATE",
            &[&identity_key],
        )
        .await
        .map_err(db::query_error)?
    {
        if !may_override(existing.get(0), actor) {
            return Err(lower_authority_denied());
        }
    }
    upsert_global_series_confirmed_sql(tx, actor, identity_id, external_id, evidence_source).await
}

/// Executes the global series mapping upsert SQL without the application-level
/// rank pre-check. Production callers use `upsert_global_series_confirmed`,
/// which performs the pre-check first. Exposed for fixed-order tests that must
/// reach the ON CONFLICT rank predicate (#7474).
pub(super) async fn upsert_global_series_confirmed_sql(
    tx: &Transaction<'_>,
    actor: i32,
    identity_id: i32,
    external_id: &str,
    evidence_source: &str,
) -> Result<i32, ApiError> {
    let identity_key = gid::comicvine_series_identity_key(external_id);
    // metadata-json-archive-read: series corrections derive the publisher from the raw provider payload (#7575 archive source of record)
    let publisher: String = tx
        .query_one(
            "SELECT COALESCE(metadata_json #>> '{publisher,name}', metadata_json->>'publisher', '') \
             FROM external_identities WHERE id = $1 AND provider = 'comicvine' AND entity_type = 'series'",
            &[&identity_id],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let edition_key = format!("series-edition:comicvine:{external_id}");
    let publisher_key = gid::publisher_key(Some(&publisher));
    // #7474: a concurrent writer can win on the other unique key; retry once.
    let row = gid::query_opt_mapping_upsert(
            tx,
            "INSERT INTO global_comicvine_series_mappings \
                (identity_key, external_identity_id, edition_key, publisher_key, volume_key, \
                 status, provenance_source, confidence, decided_by_user_id, \
                 decided_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, 'confirmed', $6, 1.0, $7, now(), now(), now()) \
             ON CONFLICT (identity_key) DO UPDATE SET \
               status = 'confirmed', \
               provenance_source = EXCLUDED.provenance_source, \
               confidence = 1.0, \
               decided_by_user_id = EXCLUDED.decided_by_user_id, \
               decided_at = now(), \
               updated_at = now() \
             WHERE global_comicvine_series_mappings.decided_by_user_id IS NULL AND EXCLUDED.decided_by_user_id = 1 \
                OR global_comicvine_series_mappings.decided_by_user_id >= EXCLUDED.decided_by_user_id \
             RETURNING id",
            &[
                &identity_key,
                &identity_id,
                &edition_key,
                &publisher_key,
                &external_id,
                &evidence_source,
                &actor,
            ],
        )
        .await
        .map_err(db::query_error)?
        .ok_or_else(lower_authority_denied)?;
    Ok(row.get(0))
}

/// Attach a thread to the exact global series identity, reusing a confirmed
/// mapping without edit permission or creating a new one only for an editor.
/// Always ensures the personal series mapping is confirmed.
pub async fn attach_series_identity(
    tx: &Transaction<'_>,
    actor: i32,
    thread_id: i32,
    comicvine_volume_id: i32,
    evidence_source: &str,
) -> Result<i32, ApiError> {
    lock_corrections(tx).await?;
    let (identity_id, external_id) = ensure_series_identity(tx, comicvine_volume_id).await?;
    tx.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', $3, 1.0, now(), now()) \
         ON CONFLICT ON CONSTRAINT uq_thread_external_series_mapping \
         DO UPDATE SET status = 'confirmed', evidence_source = EXCLUDED.evidence_source, \
                       confidence = 1.0, updated_at = now()",
        &[&thread_id, &identity_id, &evidence_source],
    )
    .await
    .map_err(db::query_error)?;
    let identity_key = gid::comicvine_series_identity_key(&external_id);
    let existing = tx
        .query_opt(
            "SELECT id, status, decided_by_user_id FROM global_comicvine_series_mappings \
             WHERE identity_key = $1 FOR UPDATE",
            &[&identity_key],
        )
        .await
        .map_err(db::query_error)?;
    let mapping_id = if let Some(row) = existing {
        let mapping_id: i32 = row.get(0);
        let status: String = row.get(1);
        if status == "confirmed" {
            Some(mapping_id)
        } else if is_editor(tx, actor).await? {
            if !may_override(row.get(2), actor) {
                return Err(lower_authority_denied());
            }
            Some(
                upsert_global_series_confirmed(
                    tx,
                    actor,
                    identity_id,
                    &external_id,
                    evidence_source,
                )
                .await?,
            )
        } else {
            None
        }
    } else if is_editor(tx, actor).await? {
        Some(
            upsert_global_series_confirmed(tx, actor, identity_id, &external_id, evidence_source)
                .await?,
        )
    } else {
        None
    };
    if let Some(mapping_id) = mapping_id {
        tx.execute(
            "UPDATE threads SET global_series_mapping_id = $2 WHERE id = $1",
            &[&thread_id, &mapping_id],
        )
        .await
        .map_err(db::query_error)?;
    }
    Ok(identity_id)
}

/// The user's thread already bound to the confirmed global series mapping for
/// this exact ComicVine volume, if one exists.
pub async fn global_series_thread(
    tx: &Transaction<'_>,
    user_id: i32,
    comicvine_volume_id: i32,
) -> Result<Option<i32>, ApiError> {
    let identity_key = gid::comicvine_series_identity_key(&comicvine_volume_id.to_string());
    let row = tx
        .query_opt(
            "SELECT t.id FROM threads t \
             JOIN global_comicvine_series_mappings g ON g.id = t.global_series_mapping_id \
             WHERE t.user_id = $1 AND g.identity_key = $2 AND g.status = 'confirmed' \
             ORDER BY t.id LIMIT 1",
            &[&user_id, &identity_key],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.map(|row| row.get(0)))
}

/// Mark canonical issue pointers for the supplied personal issues when a
/// confirmed global mapping already exists. Used by bulk series adoption.
pub async fn link_reused_issue_mappings(
    tx: &Transaction<'_>,
    issue_ids: &[i32],
) -> Result<(), ApiError> {
    if issue_ids.is_empty() {
        return Ok(());
    }
    tx.execute(
        "UPDATE issues i SET global_issue_mapping_id = g.id \
         FROM issue_external_identity_mappings m \
         JOIN global_comicvine_issue_mappings g \
           ON g.external_identity_id = m.external_identity_id \
         WHERE i.id = m.issue_id AND i.id = ANY($1::int[]) \
           AND i.global_issue_mapping_id IS NULL AND m.status = 'confirmed' \
           AND g.status = 'confirmed'",
        &[&issue_ids],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #7378 regression: `upsert_global_series_confirmed` must not let a
    /// higher-numeric-id editor overwrite user 1's confirmed global series
    /// decision. The sibling `confirmed_links::persist` writer can create the
    /// same identity concurrently, so the ON CONFLICT update is rank-guarded
    /// (mirroring `may_override`). Whichever writer commits first, user 1's
    /// authority is preserved: the final `decided_by_user_id` is always 1.
    #[tokio::test]
    async fn upsert_global_series_confirmed_preserves_user_1_authority_under_race() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&state).await;
        let mut first = state.pool.get().await.expect("first connection");
        let mut second = state.pool.get().await.expect("second connection");

        first
            .batch_execute(
                r#"INSERT INTO users (id, username, created_at, is_admin, can_edit_comicvine) VALUES
                     (1, 'authority-user-1', now(), true, true),
                     (5, 'authority-user-5', now(), true, true);
                    INSERT INTO external_identities (id, provider, entity_type, external_id,
                     external_url, metadata_json, created_at, updated_at)
                    VALUES (100, 'comicvine', 'series', '10',
                            'https://comicvine.example/volume/4050-10',
                            '{"name":"Race Series","publisher":{"id":9,"name":""}}'::jsonb,
                            now(), now());"#,
            )
            .await
            .expect("seed series authority race fixture");

        let identity_key = "identity:comicvine:series:10";

        let (_result_one, _result_five) = tokio::join!(
            async {
                let tx = first.transaction().await.expect("user 1 transaction");
                let result =
                    upsert_global_series_confirmed(&tx, 1, 100, "10", "user_confirmed").await;
                if result.is_ok() {
                    tx.commit().await.expect("user 1 commit");
                }
                result
            },
            async {
                let tx = second.transaction().await.expect("user 5 transaction");
                let result =
                    upsert_global_series_confirmed(&tx, 5, 100, "10", "user_confirmed").await;
                if result.is_ok() {
                    tx.commit().await.expect("user 5 commit");
                }
                result
            }
        );

        // User 1's authority wins regardless of which writer committed first.
        let decider: Option<i32> = first
            .query_one(
                "SELECT decided_by_user_id FROM global_comicvine_series_mappings WHERE identity_key = $1",
                &[&identity_key],
            )
            .await
            .expect("query global series decision")
            .get(0);
        assert_eq!(
            decider,
            Some(1),
            "user 1's confirmed series decision must not be overwritten by a higher-id editor"
        );
    }
}
