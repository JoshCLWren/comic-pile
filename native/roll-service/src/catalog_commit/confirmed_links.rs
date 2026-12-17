//! Keep canonical pointers in the same transaction as confirmed series mappings.
//! Never replace another reader's evidence or infer a run from a title.

use super::{db, ApiError, USER_SERIES_CONFIRMATION_EVIDENCE_SOURCE};
use tokio_postgres::Transaction;

pub(super) async fn persist(
    tx: &Transaction<'_>,
    user_id: i32,
    provider: &str,
    series_id: i32,
    thread_ids: &[i32],
    issue_ids: &[i32],
    identity_ids: &[i32],
) -> Result<(), ApiError> {
    tx.execute(
        "INSERT INTO thread_external_series_mappings
         (thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
         SELECT id, $2, 'confirmed', $3, 1.0, NOW(), NOW()
         FROM threads WHERE id = ANY($1::int[]) AND user_id = $4 ORDER BY id
         ON CONFLICT (thread_id, external_identity_id) DO UPDATE SET
           status='confirmed', evidence_source=$3, confidence=1.0, updated_at=NOW()",
        &[
            &thread_ids,
            &series_id,
            &USER_SERIES_CONFIRMATION_EVIDENCE_SOURCE,
            &user_id,
        ],
    )
    .await
    .map_err(db::query_error)?;

    if provider != "comicvine" || thread_ids.is_empty() {
        return Ok(());
    }
    // Separate statements let ON CONFLICT losers see the winning row at READ COMMITTED.
    tx.execute(
        "INSERT INTO global_comicvine_series_mappings
             (identity_key, external_identity_id, edition_key, publisher_key, volume_key, status, provenance_source)
         SELECT 'identity:comicvine:series:' || external_id, id,
                'series-edition:comicvine:' || external_id, '', external_id, 'confirmed', 'user_series_confirmation'
         FROM external_identities
         WHERE id = $1 AND provider = 'comicvine' AND entity_type = 'series'
           AND EXISTS (SELECT 1 FROM thread_external_series_mappings m JOIN threads t ON t.id = m.thread_id
                       WHERE t.user_id = $2 AND t.id = ANY($3::int[]) AND m.status = 'confirmed'
                         AND m.external_identity_id = $1)
         ON CONFLICT (external_identity_id) DO NOTHING",
        &[&series_id, &user_id, &thread_ids],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE threads t SET global_series_mapping_id = g.id
         FROM global_comicvine_series_mappings g
         WHERE t.user_id = $1 AND t.id = ANY($2::int[]) AND t.global_series_mapping_id IS NULL
           AND g.external_identity_id = $3 AND g.status = 'confirmed'
           AND NOT EXISTS (SELECT 1 FROM thread_external_series_mappings other
                           WHERE other.thread_id = t.id AND other.status = 'confirmed'
                             AND other.external_identity_id <> $3)",
        &[&user_id, &thread_ids, &series_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "INSERT INTO global_comicvine_issue_mappings
             (identity_key, external_identity_id, edition_key, series_mapping_id,
              publisher_key, volume_key, issue_number_key, status, provenance_source)
         SELECT 'identity:comicvine:issue:' || e.external_id, e.id,
                'issue-edition:comicvine:' || e.external_id, p.id, p.publisher_key,
                v.external_id, public.normalize_comicvine_issue_label(e.metadata_json->>'issue_number'), 'confirmed', 'user_series_confirmation'
         FROM external_identities e
         JOIN external_identities v ON v.id = $1 AND v.provider = 'comicvine' AND v.entity_type = 'series'
         JOIN global_comicvine_series_mappings p ON p.external_identity_id = v.id AND p.status = 'confirmed'
         WHERE e.id = ANY($2::int[]) AND e.provider = 'comicvine' AND e.entity_type = 'issue'
           AND e.metadata_json #>> '{volume,id}' = v.external_id
           AND NULLIF(btrim(e.metadata_json->>'issue_number'), '') IS NOT NULL
           AND EXISTS (SELECT 1 FROM issues i JOIN threads t ON t.id = i.thread_id
                       JOIN issue_external_identity_mappings m ON m.issue_id = i.id
                       WHERE i.id = ANY($3::int[]) AND t.user_id = $4 AND t.global_series_mapping_id = p.id
                         AND m.status = 'confirmed' AND m.external_identity_id = e.id)
         ORDER BY e.id
         ON CONFLICT (external_identity_id) DO NOTHING",
        &[&series_id, &identity_ids, &issue_ids, &user_id],
    )
    .await
    .map_err(db::query_error)?;
    tx.execute(
        "UPDATE issues i SET global_issue_mapping_id = g.id
         FROM unnest($1::int[], $2::int[]) AS a(issue_id, identity_id)
         JOIN global_comicvine_issue_mappings g ON g.external_identity_id = a.identity_id
         JOIN global_comicvine_series_mappings p ON p.id = g.series_mapping_id
         JOIN threads t ON t.global_series_mapping_id = p.id
         JOIN external_identities e ON e.id = a.identity_id
         JOIN external_identities v ON v.id = p.external_identity_id
         WHERE i.id = a.issue_id AND i.thread_id = t.id AND t.user_id = $3
           AND i.global_issue_mapping_id IS NULL AND i.merged_into_issue_id IS NULL
           AND e.metadata_json #>> '{volume,id}' = v.external_id
           AND public.normalize_comicvine_issue_label(e.metadata_json->>'issue_number') = g.issue_number_key
           AND p.external_identity_id = $4 AND p.status = 'confirmed' AND g.status = 'confirmed'
           AND EXISTS (SELECT 1 FROM issue_external_identity_mappings m
                       WHERE m.issue_id = i.id AND m.status = 'confirmed' AND m.external_identity_id = a.identity_id)
           AND NOT EXISTS (SELECT 1 FROM issue_external_identity_mappings other
                           WHERE other.issue_id = i.id AND other.status = 'confirmed'
                             AND other.external_identity_id <> a.identity_id)",
        &[&issue_ids, &identity_ids, &user_id, &series_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

#[cfg(test)]
pub(super) async fn assert_exact_links(client: &tokio_postgres::Client) {
    let count: i64 = client
        .query_one(
            "SELECT count(*) FROM issues i
             JOIN threads t ON t.id = i.thread_id
             JOIN global_comicvine_issue_mappings g ON g.id = i.global_issue_mapping_id
             JOIN global_comicvine_series_mappings s ON s.id = t.global_series_mapping_id
             JOIN issue_external_identity_mappings m ON m.issue_id = i.id
             WHERE i.id = 100 AND t.id = 10 AND s.id = g.series_mapping_id
               AND g.external_identity_id = m.external_identity_id
               AND s.identity_key = 'identity:comicvine:series:10'
               AND g.identity_key = 'identity:comicvine:issue:issue-100'
               AND g.issue_number_key = '1' AND g.status = 'confirmed'",
            &[],
        )
        .await
        .expect("canonical series and issue links")
        .get(0);
    assert_eq!(count, 1);
}
