//! Ensure shared catalog rows exist for confirmed ComicVine identity mappings
//! and link mapped issues to them. Set-based and idempotent so a second run
//! changes nothing.

use crate::{db, ApiError};
use crate::issue_identity::DbExec;

/// Links confirmed issue mappings to shared catalog rows.
///
/// For the given confirmed series identity and issue identity pairs, this
/// ensures one `catalog_series` row per series identity and one
/// `catalog_issues` row per issue identity, then sets
/// `issues.catalog_issue_id` for the mapped issues. Existing catalog rows are
/// reused (one row per provider identity); existing issue links are left
/// unchanged when they already point at the same catalog row.
pub(crate) async fn ensure_catalog_rows_for_confirmed_mappings(
    tx: &impl DbExec,
    series_identity_id: i32,
    issue_ids: &[i32],
    issue_identity_ids: &[i32],
) -> Result<(), ApiError> {
    if issue_ids.is_empty() || issue_identity_ids.is_empty() {
        ensure_catalog_series(tx, series_identity_id).await?;
        return Ok(());
    }

    ensure_catalog_series(tx, series_identity_id).await?;

    tx.run_execute(
        "INSERT INTO catalog_issues (canonical_external_identity_id, catalog_series_id, created_at, updated_at)
         SELECT DISTINCT pairs.issue_identity_id, cs.id, NOW(), NOW()
         FROM unnest($1::int[], $2::int[]) AS pairs(issue_id, issue_identity_id)
         JOIN catalog_series cs ON cs.canonical_external_identity_id = $3
         ON CONFLICT (canonical_external_identity_id) DO UPDATE
           SET catalog_series_id = COALESCE(catalog_issues.catalog_series_id, EXCLUDED.catalog_series_id),
               updated_at = NOW()",
        &[&issue_ids, &issue_identity_ids, &series_identity_id],
    )
    .await
    .map_err(db::query_error)?;

    tx.run_execute(
        "UPDATE issues i
            SET catalog_issue_id = ci.id
           FROM (SELECT DISTINCT issue_id, issue_identity_id
                   FROM unnest($1::int[], $2::int[]) AS t(issue_id, issue_identity_id)) AS pairs
           JOIN catalog_issues ci ON ci.canonical_external_identity_id = pairs.issue_identity_id
          WHERE i.id = pairs.issue_id
            AND i.catalog_issue_id IS DISTINCT FROM ci.id",
        &[&issue_ids, &issue_identity_ids],
    )
    .await
    .map_err(db::query_error)?;

    Ok(())
}

/// Links confirmed issue mappings to shared catalog rows when the series
/// identity is known from the thread's confirmed ComicVine series mapping.
///
/// This is used by mapping entry points that confirm issue identities without
/// carrying an explicit series identity id (for example CBL adoption). Only
/// canonical ComicVine series mappings are used; no name-based inference.
///
/// One statement so adoption materialization's bounded statement budget stays
/// constant (no per-row fan-out, no extra round trips per call).
pub(crate) async fn ensure_catalog_rows_for_confirmed_issue_mappings(
    tx: &impl DbExec,
    issue_ids: &[i32],
    issue_identity_ids: &[i32],
) -> Result<(), ApiError> {
    if issue_ids.is_empty() || issue_identity_ids.is_empty() {
        return Ok(());
    }

    tx.run_execute(
        "WITH pairs AS (
           SELECT DISTINCT issue_id, issue_identity_id
             FROM unnest($1::int[], $2::int[]) AS t(issue_id, issue_identity_id)
         ),
         series_map AS (
           SELECT DISTINCT tsm.external_identity_id AS series_identity_id
             FROM pairs
             JOIN issues i ON i.id = pairs.issue_id
             JOIN thread_external_series_mappings tsm
               ON tsm.thread_id = i.thread_id AND tsm.status = 'confirmed'
             JOIN external_identities se
               ON se.id = tsm.external_identity_id
              AND se.provider = 'comicvine'
              AND se.entity_type = 'series'
         ),
         upsert_series AS (
           INSERT INTO catalog_series (canonical_external_identity_id, created_at, updated_at)
           SELECT series_identity_id, NOW(), NOW()
             FROM series_map
           ORDER BY series_identity_id
           ON CONFLICT (canonical_external_identity_id) DO UPDATE SET updated_at = NOW()
           RETURNING id, canonical_external_identity_id
         ),
         issue_series_candidates AS (
           SELECT DISTINCT pairs.issue_identity_id, us.id AS catalog_series_id
             FROM pairs
             JOIN issues i ON i.id = pairs.issue_id
             JOIN thread_external_series_mappings tsm
               ON tsm.thread_id = i.thread_id AND tsm.status = 'confirmed'
             JOIN external_identities se
               ON se.id = tsm.external_identity_id
              AND se.provider = 'comicvine'
              AND se.entity_type = 'series'
             JOIN upsert_series us ON us.canonical_external_identity_id = se.id
         ),
         issue_series AS (
           SELECT DISTINCT ON (c.issue_identity_id)
                  c.issue_identity_id,
                  c.catalog_series_id
             FROM issue_series_candidates c
             LEFT JOIN catalog_issues existing
               ON existing.canonical_external_identity_id = c.issue_identity_id
            ORDER BY c.issue_identity_id,
                     CASE
                       WHEN existing.catalog_series_id IS NOT NULL
                        AND existing.catalog_series_id = c.catalog_series_id
                         THEN 0
                       ELSE 1
                     END,
                     c.catalog_series_id
         ),
         upsert_issues AS (
           INSERT INTO catalog_issues (canonical_external_identity_id, catalog_series_id, created_at, updated_at)
           SELECT issue_identity_id, catalog_series_id, NOW(), NOW()
             FROM issue_series
           ORDER BY issue_identity_id
           ON CONFLICT (canonical_external_identity_id) DO UPDATE
             SET catalog_series_id = COALESCE(catalog_issues.catalog_series_id, EXCLUDED.catalog_series_id),
                 updated_at = NOW()
           RETURNING id, canonical_external_identity_id
         )
         UPDATE issues i
            SET catalog_issue_id = ui.id
           FROM pairs
           JOIN upsert_issues ui ON ui.canonical_external_identity_id = pairs.issue_identity_id
          WHERE i.id = pairs.issue_id
            AND i.catalog_issue_id IS DISTINCT FROM ui.id",
        &[&issue_ids, &issue_identity_ids],
    )
    .await
    .map_err(db::query_error)?;

    Ok(())
}

async fn ensure_catalog_series(
    tx: &impl DbExec,
    series_identity_id: i32,
) -> Result<(), ApiError> {
    tx.run_execute(
        "INSERT INTO catalog_series (canonical_external_identity_id, created_at, updated_at)
         VALUES ($1, NOW(), NOW())
         ON CONFLICT (canonical_external_identity_id) DO UPDATE SET updated_at = NOW()",
        &[&series_identity_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, test_support};
    use std::sync::Arc;

    async fn fixture() -> (Arc<crate::AppState>, tokio::sync::MutexGuard<'static, ()>) {
        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("fixture connection");
        conn.batch_execute(
            r#"
            INSERT INTO users (id, username, created_at) VALUES
                (9101, 'catalog-a', NOW()),
                (9102, 'catalog-b', NOW());
            INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES
                (8001, 'comicvine', 'series', '4050-1000', '{}'::json, NOW(), NOW()),
                (8101, 'comicvine', 'issue', '4000-1', '{}'::json, NOW(), NOW());
            INSERT INTO threads
                (id, user_id, title, issues_remaining, queue_position, status, created_at)
            VALUES
                (9201, 9101, 'A thread', 1, 1, 'active', NOW()),
                (9401, 9102, 'B thread', 1, 1, 'active', NOW());
            INSERT INTO issues
                (id, thread_id, issue_number, status, created_at, position)
            VALUES
                (9301, 9201, '1', 'unread', NOW(), 1),
                (9501, 9401, '1', 'unread', NOW(), 1);
            INSERT INTO issue_external_identity_mappings
                (id, issue_id, external_identity_id, status, evidence_source, created_at, updated_at)
            VALUES
                (9601, 9301, 8101, 'confirmed', 'test', NOW(), NOW()),
                (9602, 9501, 8101, 'confirmed', 'test', NOW(), NOW());
            "#,
        )
        .await
        .expect("seed catalog link fixture");
        drop(conn);
        (state, guard)
    }

    #[tokio::test]
    async fn mapped_comics_share_catalog_row_and_rerun_is_noop() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        let tx = conn.transaction().await.expect("tx");
        ensure_catalog_rows_for_confirmed_mappings(&tx, 8001, &[9301, 9501], &[8101, 8101])
            .await
            .expect("link mappings");
        tx.commit().await.expect("commit");
        drop(conn);

        let conn = db::checkout(&state).await.expect("read connection");
        let rows = conn
            .query(
                "SELECT i.id, i.catalog_issue_id, ci.canonical_external_identity_id
                   FROM issues i
                   LEFT JOIN catalog_issues ci ON ci.id = i.catalog_issue_id
                  WHERE i.id IN (9301, 9501)
                  ORDER BY i.id",
                &[],
            )
            .await
            .expect("select linked issues");
        assert_eq!(rows.len(), 2);
        let first: Option<i64> = rows[0].get("catalog_issue_id");
        let second: Option<i64> = rows[1].get("catalog_issue_id");
        assert!(first.is_some(), "first mapped issue should be linked");
        assert_eq!(first, second, "same comicvine issue shares one catalog row");
        let canonical: i32 = rows[0].get("canonical_external_identity_id");
        assert_eq!(canonical, 8101);

        let catalog_issue_count: i64 = conn
            .query_one("SELECT COUNT(*) FROM catalog_issues", &[])
            .await
            .expect("count catalog issues")
            .get(0);
        let catalog_series_count: i64 = conn
            .query_one("SELECT COUNT(*) FROM catalog_series", &[])
            .await
            .expect("count catalog series")
            .get(0);
        assert_eq!(catalog_issue_count, 1);
        assert_eq!(catalog_series_count, 1);
        drop(conn);

        // A second run changes nothing.
        let mut conn2 = db::checkout(&state).await.expect("connection2");
        let tx2 = conn2.transaction().await.expect("tx2");
        ensure_catalog_rows_for_confirmed_mappings(&tx2, 8001, &[9301, 9501], &[8101, 8101])
            .await
            .expect("relink mappings");
        tx2.commit().await.expect("commit2");
        drop(conn2);

        let conn = db::checkout(&state).await.expect("read connection2");
        let catalog_issue_count2: i64 = conn
            .query_one("SELECT COUNT(*) FROM catalog_issues", &[])
            .await
            .expect("count catalog issues2")
            .get(0);
        let links: Vec<Option<i64>> = conn
            .query(
                "SELECT catalog_issue_id FROM issues WHERE id IN (9301, 9501) ORDER BY id",
                &[],
            )
            .await
            .expect("links after rerun")
            .into_iter()
            .map(|r| r.get(0))
            .collect();
        assert_eq!(catalog_issue_count2, 1);
        assert_eq!(links, vec![first, second]);
    }

    #[tokio::test]
    async fn unmapped_comic_stays_unlinked() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("read connection");
        // 9301/9501 are mapped but we never linked them; insert an unmapped issue.
        conn.execute(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
             VALUES (9999, 9201, '2', 'unread', NOW(), 2)",
            &[],
        )
        .await
        .expect("insert unmapped");

        // Running the linker for the mapped issues must not link the unrelated one.
        let tx = conn.transaction().await.expect("tx");
        ensure_catalog_rows_for_confirmed_mappings(&tx, 8001, &[9301], &[8101])
            .await
            .expect("link mapped only");
        tx.commit().await.expect("commit");
        drop(conn);

        let conn = db::checkout(&state).await.expect("read after link");
        let catalog_issue_id: Option<i64> = conn
            .query_one("SELECT catalog_issue_id FROM issues WHERE id = 9999", &[])
            .await
            .expect("select unmapped")
            .get(0);
        assert_eq!(catalog_issue_id, None);
        let linked: Option<i64> = conn
            .query_one("SELECT catalog_issue_id FROM issues WHERE id = 9301", &[])
            .await
            .expect("select mapped")
            .get(0);
        assert!(linked.is_some());
    }

    #[tokio::test]
    async fn derived_series_mapping_links_cbl_style_confirmations() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        // Confirm the thread series mapping (the precondition CBL adoption relies on).
        conn.batch_execute(
            r#"
            INSERT INTO thread_external_series_mappings
                (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
            VALUES
                (9701, 9201, 8001, 'confirmed', 'test', NOW(), NOW()),
                (9702, 9401, 8001, 'confirmed', 'test', NOW(), NOW());
            "#,
        )
        .await
        .expect("seed series mappings");

        let tx = conn.transaction().await.expect("tx");
        ensure_catalog_rows_for_confirmed_issue_mappings(&tx, &[9301, 9501], &[8101, 8101])
            .await
            .expect("link via derived series mapping");
        tx.commit().await.expect("commit");
        drop(conn);

        let conn = db::checkout(&state).await.expect("read connection");
        let rows = conn
            .query(
                "SELECT i.id, i.catalog_issue_id
                   FROM issues i
                  WHERE i.id IN (9301, 9501)
                  ORDER BY i.id",
                &[],
            )
            .await
            .expect("select linked issues");
        let first: Option<i64> = rows[0].get("catalog_issue_id");
        let second: Option<i64> = rows[1].get("catalog_issue_id");
        assert!(first.is_some());
        assert_eq!(first, second, "same comicvine issue shares one catalog row");
        let catalog_issue_count: i64 = conn
            .query_one("SELECT COUNT(*) FROM catalog_issues", &[])
            .await
            .expect("count catalog issues")
            .get(0);
        assert_eq!(catalog_issue_count, 1);
    }

    #[tokio::test]
    async fn derived_series_mapping_skips_when_thread_series_unmapped() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        let tx = conn.transaction().await.expect("tx");
        // No thread_external_series_mappings rows exist; linking must not guess.
        ensure_catalog_rows_for_confirmed_issue_mappings(&tx, &[9301], &[8101])
            .await
            .expect("skip without series mapping");
        tx.commit().await.expect("commit");
        drop(conn);

        let conn = db::checkout(&state).await.expect("read connection");
        let catalog_issue_id: Option<i64> = conn
            .query_one("SELECT catalog_issue_id FROM issues WHERE id = 9301", &[])
            .await
            .expect("select issue")
            .get(0);
        assert_eq!(catalog_issue_id, None);
        let count: i64 = conn
            .query_one("SELECT COUNT(*) FROM catalog_issues", &[])
            .await
            .expect("count")
            .get(0);
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn derived_series_mapping_collapses_multiple_series_mappings_per_thread() {
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        conn.batch_execute(
            r#"
            INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES
                (8002, 'comicvine', 'series', '4050-1001', '{}'::json, NOW(), NOW());
            INSERT INTO thread_external_series_mappings
                (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
            VALUES
                (9701, 9201, 8001, 'confirmed', 'test', NOW(), NOW()),
                (9702, 9201, 8002, 'confirmed', 'test', NOW(), NOW());
            "#,
        )
        .await
        .expect("seed conflicting series mappings");

        let tx = conn.transaction().await.expect("tx");
        ensure_catalog_rows_for_confirmed_issue_mappings(&tx, &[9301], &[8101])
            .await
            .expect("link with multiple series mappings");
        tx.commit().await.expect("commit");
        drop(conn);

        let conn = db::checkout(&state).await.expect("read connection");
        let catalog_issue_id: Option<i64> = conn
            .query_one("SELECT catalog_issue_id FROM issues WHERE id = 9301", &[])
            .await
            .expect("select linked issue")
            .get(0);
        assert!(catalog_issue_id.is_some(), "issue should be linked");
        let catalog_issue_count: i64 = conn
            .query_one("SELECT COUNT(*) FROM catalog_issues", &[])
            .await
            .expect("count catalog issues")
            .get(0);
        let catalog_series_count: i64 = conn
            .query_one("SELECT COUNT(*) FROM catalog_series", &[])
            .await
            .expect("count catalog series")
            .get(0);
        assert_eq!(catalog_issue_count, 1);
        assert_eq!(catalog_series_count, 2, "both series identities get catalog rows");
    }
}
