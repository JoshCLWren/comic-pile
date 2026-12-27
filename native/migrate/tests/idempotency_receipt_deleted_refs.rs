#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Production-shaped rehearsal for `U1797813566__idempotency_receipt_tables`:
//! receipts that name issues or threads a reader deleted after the commit.
//!
//! On production (read-only check, 2026-12-21) 339 issue id elements and 9
//! cover outcomes named deleted rows, including issue 1171918 in a
//! `needs_review_issue_ids` list. Every child FK is ON DELETE CASCADE, so the
//! copy skips those ids (counted with a NOTICE) instead of failing on the FK.
//! Live ids still copy at their JSON position, and the shape refusals in
//! `idempotency_receipt_refusals.rs` still abort the migration.
//!
//! Each test creates and drops its own scratch database on the local
//! disposable server named by `MIGRATE_TEST_DATABASE_URL`.

use tokio_postgres::Client;

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_migrations.rs"]
mod receipt_migrations;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_migrations::{real_migrations, refinery_migrations, run_migrations, target_version};
use receipt_scratch::Scratch;

/// One reader with a live thread and two live issues, plus an issue and a
/// thread that existed when the receipt was written and were deleted later.
async fn seed_with_deleted_rows(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username, created_at)
            VALUES (764900, 'receipt-deleted-owner', NOW());
            INSERT INTO public.threads
              (id, user_id, title, format, issues_remaining, queue_position, status, created_at)
            VALUES
              (764901, 764900, 'Live Series', 'Comic', 3, 1, 'active', NOW()),
              (764902, 764900, 'Deleted Series', 'Comic', 0, 2, 'active', NOW());
            INSERT INTO public.issues
              (id, thread_id, issue_number, status, read_at, created_at, position)
            VALUES
              (764910, 764901, '1', 'unread', NULL, NOW(), 1),
              (764911, 764901, '2', 'unread', NULL, NOW(), 2),
              (764912, 764901, '3', 'unread', NULL, NOW(), 3);
            INSERT INTO public.external_identities
              (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (764920, 'comicvine', 'series', '4050-7649', '{}'::json, NOW(), NOW());
            "#,
        )
        .await
        .unwrap();

    // 1171918 mirrors the production id that stopped the deploy: it never
    // exists in this database. 764912 and thread 764902 are deleted below.
    let payload = r#"{"idempotency_key": "key-deleted",
         "confirmed_issue_ids": [764910, 764912],
         "already_confirmed_issue_ids": [764912],
         "needs_review_issue_ids": [1171918],
         "hydration_queued_issue_ids": [764912, 764911],
         "series_mapping": {"provider": "comicvine", "external_id": "4050-7649",
                            "status": "confirmed",
                            "evidence_source": "user_series_confirmation"},
         "refused_rows": [{"row_id": "row-refused", "issue_id": 764912,
                           "thread_id": 764902,
                           "reason_code": "row_not_applicable",
                           "correlation_id": "corr-deleted"}],
         "cover_outcomes": [
           {"row_id": "row-live", "issue_id": 764910, "thread_id": 764901,
            "status": "saved"},
           {"row_id": "row-deleted-issue", "issue_id": 764912, "thread_id": 764901,
            "status": "saved"},
           {"row_id": "row-deleted-thread", "issue_id": null, "thread_id": 764902,
            "status": "unresolved", "reason_code": "provider_has_no_artwork"}
         ]}"#;
    client
        .execute(
            "INSERT INTO public.catalog_commit_receipts
               (id, user_id, idempotency_key, endpoint, request_fingerprint,
                response_json, created_at, updated_at)
             VALUES (764950, 764900, 'key-deleted', 'catalog_series_mapping_commit',
                     'fp-deleted', $1::text::json, NOW(), NOW())",
            &[&payload],
        )
        .await
        .unwrap();

    client
        .batch_execute(
            "DELETE FROM public.issues WHERE id = 764912;
             DELETE FROM public.threads WHERE id = 764902;",
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn deleted_issue_and_thread_ids_are_skipped_not_refused() {
    let mut migrations = real_migrations();
    let version = target_version(&migrations);
    // Only migrations through the one under test (#7648): later migrations
    // (#7661's drop) need its tables and remove the JSON columns it reads.
    migrations.retain(|(candidate, _, _)| *candidate <= version);
    let prior = refinery_migrations(&migrations, Some(version));
    let all = refinery_migrations(&migrations, None);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    seed_with_deleted_rows(&client).await;
    run_migrations(&mut client, &all).await;

    // Live ids keep their JSON position; deleted ids leave a gap.
    let issues: Vec<(String, i32, i32)> = client
        .query(
            "SELECT outcome, position, issue_id
             FROM public.catalog_commit_receipt_issues
             WHERE receipt_id = 764950 ORDER BY outcome, position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        issues,
        vec![
            ("confirmed".to_string(), 0, 764910),
            ("hydration_queued".to_string(), 1, 764911),
        ]
    );

    // A cover row is skipped when its issue or its thread is gone.
    let covers: Vec<(i32, String)> = client
        .query(
            "SELECT position, row_id FROM public.catalog_commit_receipt_covers
             WHERE receipt_id = 764950 ORDER BY position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(covers, vec![(0, "row-live".to_string())]);

    // A refused row is diagnostic and keeps its row with NULL ids, as before.
    let refused = client
        .query_one(
            "SELECT row_id, issue_id, thread_id
             FROM public.catalog_commit_receipt_refused_rows
             WHERE receipt_id = 764950",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(refused.get::<_, String>(0), "row-refused");
    assert_eq!(refused.get::<_, Option<i32>>(1), None);
    assert_eq!(refused.get::<_, Option<i32>>(2), None);

    let series: i64 = client
        .query_one(
            "SELECT count(*) FROM public.catalog_commit_receipt_series
             WHERE receipt_id = 764950",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(series, 1);

    // The JSON column is untouched, so the skipped ids are still on record.
    let kept: String = client
        .query_one(
            "SELECT response_json -> 'needs_review_issue_ids' ->> 0
             FROM public.catalog_commit_receipts WHERE id = 764950",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(kept, "1171918");

    drop(client);
    db.drop_database().await;
}
