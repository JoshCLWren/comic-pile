//! Keep canonical pointers in the same transaction as confirmed series mappings.
//! Never replace another reader's evidence or infer a run from a title.

use super::{db, ApiError, USER_SERIES_CONFIRMATION_EVIDENCE_SOURCE};
use crate::comicvine_global_identity;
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
    let publisher_key = tx
        .query_opt(
            "SELECT metadata_json #>> '{publisher,name}' FROM external_identities
             WHERE id = $1 AND provider = 'comicvine' AND entity_type = 'series'",
            &[&series_id],
        )
        .await
        .map_err(db::query_error)?
        .and_then(|row| row.get::<_, Option<String>>(0))
        .unwrap_or_default();
    let publisher_key = comicvine_global_identity::publisher_key(Some(&publisher_key));

    // Separate statements let ON CONFLICT losers see the winning row at READ COMMITTED.
    // Re-confirming an existing global decision is authority-gated: the rank
    // comparison mirrors comicvine_corrections::may_override. A concurrent
    // writer that creates the row after this statement's snapshot is checked by
    // the same predicate, so a lost race can never take over a decision (#6518).
    let editor = crate::comicvine_corrections::is_editor(tx, user_id).await?;
    // #7474: a concurrent writer can win on the other unique key; retry once.
    comicvine_global_identity::execute_mapping_upsert(
        tx,
        "INSERT INTO global_comicvine_series_mappings
             (identity_key, external_identity_id, edition_key, publisher_key, volume_key, status, provenance_source,
              decided_by_user_id, decided_at)
         SELECT 'identity:comicvine:series:' || external_id, id,
                'series-edition:comicvine:' || external_id, $4, external_id, 'confirmed', 'user_series_confirmation',
                $2, NOW()
         FROM external_identities
         WHERE id = $1 AND provider = 'comicvine' AND entity_type = 'series'
           AND EXISTS (SELECT 1 FROM thread_external_series_mappings m JOIN threads t ON t.id = m.thread_id
                       WHERE t.user_id = $2 AND t.id = ANY($3::int[]) AND m.status = 'confirmed'
                         AND m.external_identity_id = $1)
         ON CONFLICT (external_identity_id) DO UPDATE SET
           status = 'confirmed',
           provenance_source = EXCLUDED.provenance_source,
           decided_by_user_id = EXCLUDED.decided_by_user_id,
           decided_at = NOW(),
           updated_at = NOW()
         WHERE global_comicvine_series_mappings.status IS DISTINCT FROM 'confirmed'
           AND $5::boolean
           AND (global_comicvine_series_mappings.decided_by_user_id IS NULL AND $2 = 1
                OR global_comicvine_series_mappings.decided_by_user_id >= $2)",
        &[&series_id, &user_id, &thread_ids, &publisher_key, &editor],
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
    // #7474: a concurrent writer can win on the other unique key; retry once.
    comicvine_global_identity::execute_mapping_upsert(
        tx,
        "INSERT INTO global_comicvine_issue_mappings
             (identity_key, external_identity_id, edition_key, series_mapping_id,
              publisher_key, volume_key, issue_number_key, status, provenance_source,
              decided_by_user_id, decided_at)
         SELECT 'identity:comicvine:issue:' || e.external_id, e.id,
                'issue-edition:comicvine:' || e.external_id, p.id, p.publisher_key,
                v.external_id, public.normalize_comicvine_issue_label(e.metadata_json->>'issue_number'), 'confirmed', 'user_series_confirmation',
                $4, NOW()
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
         ON CONFLICT (external_identity_id) DO UPDATE SET
           status = 'confirmed',
           provenance_source = EXCLUDED.provenance_source,
           decided_by_user_id = EXCLUDED.decided_by_user_id,
           decided_at = NOW(),
           updated_at = NOW()
         WHERE global_comicvine_issue_mappings.status IS DISTINCT FROM 'confirmed'
           AND global_comicvine_issue_mappings.series_mapping_id = EXCLUDED.series_mapping_id
           AND $5::boolean
           AND (global_comicvine_issue_mappings.decided_by_user_id IS NULL AND $4 = 1
                OR global_comicvine_issue_mappings.decided_by_user_id >= $4)",
        &[&series_id, &identity_ids, &issue_ids, &user_id, &editor],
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
           AND public.normalize_comicvine_issue_label(e.metadata_json->>'issue_number') = public.normalize_comicvine_issue_label(g.issue_number_key)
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

#[cfg(test)]
mod authority_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// #7294: provider '001' must link to existing canonical issue '1' when
    /// normalizing the issue number. Without normalization, the UPDATE comparison
    /// '001' = '1' fails, leaving the pointer null despite a successful receipt.
    /// Additionally, '2B' must NOT match '2' (different normalized issue_number).
    #[tokio::test]
    async fn confirmed_links_normalizes_issue_number_for_reused_canonical() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&state).await;
        let mut connection = state.pool.get().await.expect("database connection");

        // Setup: user has a thread with 2 issues - issue 1 and issue 2, both already confirmed
        // Issue 1 has issue_number '1' with mapping 100 (issue_number_key = '1')
        // Issue 2 has issue_number '2' with mapping 200 (issue_number_key = '2')
        connection
            .batch_execute(
                r#"INSERT INTO users (id, username, created_at, is_admin)
                 VALUES (1, 'reused-canonical-test', now(), false);
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, queue_position, status,
                      total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                      queue_position_is_manual)
                 VALUES (10, 1, 'Test Series', 2, 1, 'active', 2, now(), false, false,
                         '[]', false);
                 -- Issue 100: first issue with issue_number '1'
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (100, 10, '1', 'unread', now(), 1);
                 INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json,
                      created_at, updated_at)
                 VALUES (10, 'comicvine', 'series', '10',
                         'https://comicvine.example/series-10',
                         '{"name":"Trusted Series","publisher":{"id":9,"name":""}}'::jsonb,
                         now(), now());
                 INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json,
                      created_at, updated_at)
                 VALUES (100, 'comicvine', 'issue', 'issue-100',
                         'https://comicvine.example/issue-100',
                         '{"name":"Test Issue One","volume":{"id":10,"name":"Test Series"},"issue_number":"1"}'::jsonb,
                         now(), now());
                 INSERT INTO global_comicvine_series_mappings
                     (id, identity_key, external_identity_id, edition_key, publisher_key, volume_key, status, provenance_source)
                 VALUES (10, 'identity:comicvine:series:10', 10,
                         'series-edition:comicvine:10', '', '10', 'confirmed', 'manual_backfill');
                 -- Mapping 100 for issue_number '1' (external_identity_id = 100 matches the identity)
                 INSERT INTO global_comicvine_issue_mappings
                     (id, identity_key, external_identity_id, edition_key, series_mapping_id,
                      publisher_key, volume_key, issue_number_key, status, provenance_source)
                 VALUES (100, 'identity:comicvine:issue:issue-100', 100,
                         'issue-edition:comicvine:issue-100', 10,
                         '', '10', '1', 'confirmed', 'manual_backfill');
                 INSERT INTO issue_external_identity_mappings
                     (issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
                 SELECT 100, 100, 'confirmed', 'manual_backfill', 1.0, now(), now(), '{}'::jsonb;
                 -- Issue 101: second issue with issue_number '2'
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (101, 10, '2', 'unread', now(), 2);
                 INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json,
                      created_at, updated_at)
                 VALUES (101, 'comicvine', 'issue', 'issue-101',
                         'https://comicvine.example/issue-101',
                         '{"name":"Test Issue Two","volume":{"id":10,"name":"Test Series"},"issue_number":"2"}'::jsonb,
                         now(), now());
                 -- Mapping 200 for issue_number '2' (external_identity_id = 101 matches the identity)
                 INSERT INTO global_comicvine_issue_mappings
                     (id, identity_key, external_identity_id, edition_key, series_mapping_id,
                      publisher_key, volume_key, issue_number_key, status, provenance_source)
                 VALUES (200, 'identity:comicvine:issue:issue-101', 101,
                         'issue-edition:comicvine:issue-101', 10,
                         '', '10', '2', 'confirmed', 'manual_backfill');
                 INSERT INTO issue_external_identity_mappings
                     (issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
                 SELECT 101, 101, 'confirmed', 'manual_backfill', 1.0, now(), now(), '{}'::jsonb;"#,
            )
            .await
            .expect("seed two confirmed issues with mappings");

        // Test 001: New confirmation for issue '1' with provider '001' should link to existing mapping 100
        // because '001' normalizes to '1'
        connection
            .batch_execute(
                r#"INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (102, 10, '3', 'unread', now(), 3);
                 INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json,
                      created_at, updated_at)
                 VALUES (102, 'comicvine', 'issue', 'issue-102',
                         'https://comicvine.example/issue-102',
                         '{"name":"Test Issue One Copy","volume":{"id":10,"name":"Test Series"},"issue_number":"001"}'::jsonb,
                         now(), now());
                 INSERT INTO issue_external_identity_mappings
                     (issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
                 SELECT 102, 102, 'confirmed', 'test', 1.0, now(), now(), '{}'::jsonb;"#,
            )
            .await
            .expect("seed new issue with provider issue_number '001'");

        let tx = connection.transaction().await.expect("transaction");
        persist(&tx, 1, "comicvine", 10, &[10], &[102], &[102])
            .await
            .expect("persist should succeed");
        tx.commit().await.expect("transaction commit");

        // Issue 102 should have a mapping with issue_number_key = '1' (normalized from '001')
        let mapping_id: Option<i32> = connection
            .query_one(
                "SELECT global_issue_mapping_id FROM issues WHERE id = 102",
                &[],
            )
            .await
            .expect("query issue 102")
            .get::<_, Option<i32>>(0);
        // The mapping should have issue_number_key = '1' (normalized from '001')
        let mapping = connection
            .query_one(
                "SELECT issue_number_key FROM global_comicvine_issue_mappings WHERE id = $1",
                &[&mapping_id.unwrap()],
            )
            .await
            .expect("query mapping");
        assert_eq!(
            mapping.get::<_, String>("issue_number_key"),
            "1",
            "issue 102 with provider issue_number '001' should link to a mapping with issue_number_key '1'"
        );

        // Test 002: Issue with provider '2B' should NOT merge with existing issue '2'
        // because '2B' normalizes to '2b', which is different from '2'
        connection
            .batch_execute(
                r#"INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (103, 10, '4', 'unread', now(), 4);
                 INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json,
                      created_at, updated_at)
                 VALUES (103, 'comicvine', 'issue', 'issue-103',
                         'https://comicvine.example/issue-103',
                         '{"name":"Test Issue Two B","volume":{"id":10,"name":"Test Series"},"issue_number":"2B"}'::jsonb,
                         now(), now());
                 INSERT INTO issue_external_identity_mappings
                     (issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
                 SELECT 103, 103, 'confirmed', 'test', 1.0, now(), now(), '{}'::jsonb;"#,
            )
            .await
            .expect("seed new issue with provider issue_number '2B'");

        let tx2 = connection.transaction().await.expect("transaction 2");
        persist(&tx2, 1, "comicvine", 10, &[10], &[103], &[103])
            .await
            .expect("persist should succeed for 2B");
        tx2.commit().await.expect("transaction commit 2");

        // Issue 103 should have a mapping with issue_number_key = '2b' (normalized from '2B')
        let mapping_id_103: Option<i32> = connection
            .query_one(
                "SELECT global_issue_mapping_id FROM issues WHERE id = 103",
                &[],
            )
            .await
            .expect("query issue 103")
            .get::<_, Option<i32>>(0);
        // '2B' normalizes to '2b', which should NOT match '2'
        // So mapping should exist for '2b', not for '2'
        let mapping_103 = connection
            .query_one(
                "SELECT issue_number_key FROM global_comicvine_issue_mappings WHERE id = $1",
                &[&mapping_id_103.unwrap()],
            )
            .await
            .expect("query mapping");
        assert_eq!(
            mapping_103.get::<_, String>("issue_number_key"),
            "2b",
            "issue 103 with provider issue_number '2B' should link to a mapping with issue_number_key '2b', not '2'"
        );
    }

    /// #7294 / AGENTS.md: new writer must have a concurrent DB regression test
    /// against a real sibling writer covering its actual writes. Races
    /// `confirmed_links::persist` against the comicvine issue-import sibling
    /// writer that also owns `thread_external_series_mappings`.
    #[tokio::test]
    async fn concurrent_persist_races_issue_import_series_mapping_sibling() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _db = crate::test_support::reset_for_test(&state).await;
        let mut first = state.pool.get().await.expect("first connection");
        let mut second = state.pool.get().await.expect("second connection");
        first
            .batch_execute(
                r#"INSERT INTO users (id, username, created_at, is_admin)
                 VALUES (1, 'concurrent-confirmed-links', now(), false);
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, queue_position, status,
                      total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                      queue_position_is_manual)
                 VALUES (10, 1, 'Concurrent Series', 1, 1, 'active', 1, now(), false, false,
                         '[]', false);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (100, 10, '1', 'unread', now(), 1);
                 INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json,
                      created_at, updated_at)
                 VALUES (10, 'comicvine', 'series', '10',
                         'https://comicvine.example/volume/4050-10',
                         '{"name":"Concurrent Series","publisher":{"id":9,"name":"Pub"}}'::jsonb,
                         now(), now());
                 INSERT INTO external_identities (id, provider, entity_type, external_id, external_url, metadata_json,
                      created_at, updated_at)
                 VALUES (100, 'comicvine', 'issue', 'issue-100',
                         'https://comicvine.example/issue-100',
                         '{"name":"Concurrent Issue","volume":{"id":10,"name":"Concurrent Series"},"issue_number":"1"}'::jsonb,
                         now(), now());
                 INSERT INTO issue_external_identity_mappings
                     (issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
                 VALUES (100, 100, 'confirmed', 'test', 1.0, now(), now(), '{}'::jsonb);"#,
            )
            .await
            .expect("seed concurrent confirmed_links fixture");

        let (persist_result, sibling_result) = tokio::join!(
            async {
                let tx = first.transaction().await.expect("persist transaction");
                let result = persist(&tx, 1, "comicvine", 10, &[10], &[100], &[100]).await;
                if result.is_ok() {
                    tx.commit().await.expect("persist commit");
                }
                result
            },
            async {
                let tx = second.transaction().await.expect("sibling transaction");
                let result =
                    crate::comicvine_v2::issue_import::record_series_mapping(&tx, 1, 10, 10).await;
                if result.is_ok() {
                    tx.commit().await.expect("sibling commit");
                }
                result
            }
        );

        persist_result.expect("confirmed_links::persist under sibling race");
        sibling_result.expect("issue_import sibling under confirmed_links race");

        // Persist's actual writes must have taken effect: canonical series/issue
        // mappings and thread/issue pointers linked to the exact confirmed identity.
        let row = first
            .query_one(
                "SELECT t.global_series_mapping_id, i.global_issue_mapping_id,
                        g.external_identity_id AS issue_identity_id,
                        s.external_identity_id AS series_identity_id,
                        g.issue_number_key, g.status
                 FROM threads t
                 JOIN issues i ON i.thread_id = t.id
                 JOIN global_comicvine_issue_mappings g ON g.id = i.global_issue_mapping_id
                 JOIN global_comicvine_series_mappings s ON s.id = t.global_series_mapping_id
                 WHERE t.id = 10 AND i.id = 100",
                &[],
            )
            .await
            .expect("canonical links persisted");
        assert!(
            row.get::<_, Option<i32>>(0).is_some(),
            "thread global series pointer"
        );
        assert!(
            row.get::<_, Option<i32>>(1).is_some(),
            "issue global issue pointer"
        );
        assert_eq!(row.get::<_, i32>(2), 100, "issue identity");
        assert_eq!(row.get::<_, i32>(3), 10, "series identity");
        assert_eq!(row.get::<_, String>(4), "1", "normalized issue key");
        assert_eq!(row.get::<_, String>(5), "confirmed");

        let mapping_count: i64 = first
            .query_one(
                "SELECT count(*) FROM thread_external_series_mappings
                 WHERE thread_id = 10 AND external_identity_id = 10 AND status = 'confirmed'",
                &[],
            )
            .await
            .expect("thread mapping count")
            .get(0);
        assert_eq!(
            mapping_count, 1,
            "sibling + persist converge on one confirmed mapping"
        );
    }
}
