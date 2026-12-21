#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed refusals for the #7648 additive receipt normalization
//! (`U1797813566__idempotency_receipt_tables`): each malformed payload aborts
//! the migration before anything is copied, and the rolled-back transaction
//! leaves no typed table behind.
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

/// Malformed seeds run before the target migration; each must refuse it.
async fn seed_malformed_base(client: &Client) {
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username, created_at)
            VALUES (764800, 'receipt-owner', NOW());
            INSERT INTO public.cbl_sources
              (id, repository, revision_sha, synced_at, created_at, updated_at)
            VALUES (764830, 'fixture/receipts', 'rev-receipts', NOW(), NOW(), NOW());
            INSERT INTO public.cbl_source_lists
              (id, source_id, source_path, name, declared_issue_count, content_hash,
               revision_sha, active, created_at, updated_at)
            VALUES (764831, 764830, 'Fixture/Bad.cbl', 'Bad', 1, 'hash', 'rev', TRUE, NOW(), NOW());
            "#,
        )
        .await
        .unwrap();
}

/// One malformed payload per scratch database: the migration raises with its
/// own message and the transaction rolls back, so no partial copy exists.
async fn assert_malformed_raises(label: &str, seed_sql: &str, payload: &str) {
    let migrations = real_migrations();
    let version = target_version(&migrations);
    let prior = refinery_migrations(&migrations, Some(version));
    let all = refinery_migrations(&migrations, None);

    let db = Scratch::create().await;
    let mut client = db.client().await;
    run_migrations(&mut client, &prior).await;
    seed_malformed_base(&client).await;
    client.execute(seed_sql, &[&payload]).await.unwrap();

    let mut runner = refinery::Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let error = runner.run_async(&mut client).await.unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("idempotency receipt normalization refused"),
        "{label}: expected the #7648 refusal, got {message}"
    );

    for table in [
        "catalog_commit_receipt_series",
        "catalog_commit_receipt_issues",
        "cbl_adoption_receipt_positions",
        "cbl_adoption_receipt_overlap_decisions",
    ] {
        let exists: bool = client
            .query_one(
                &format!("SELECT to_regclass('public.{table}') IS NOT NULL"),
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert!(
            !exists,
            "{label}: the failed migration must not leave {table} behind"
        );
    }

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn catalog_issue_id_outside_the_pinned_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad issue id",
        "INSERT INTO public.catalog_commit_receipts
           (id, user_id, idempotency_key, endpoint, request_fingerprint,
            response_json, created_at, updated_at)
         VALUES (764850, 764800, 'bad', 'catalog_series_mapping_commit', 'fp',
                 $1::text::json, NOW(), NOW())",
        r#"{"confirmed_issue_ids": ["not-an-id"]}"#,
    )
    .await;
}

#[tokio::test]
async fn catalog_series_mapping_without_identity_aborts_the_migration() {
    assert_malformed_raises(
        "orphan series",
        "INSERT INTO public.catalog_commit_receipts
           (id, user_id, idempotency_key, endpoint, request_fingerprint,
            response_json, created_at, updated_at)
         VALUES (764850, 764800, 'bad', 'catalog_series_mapping_commit', 'fp',
                 $1::text::json, NOW(), NOW())",
        r#"{"series_mapping": {"provider": "comicvine",
             "external_id": "missing-series", "status": "confirmed",
             "evidence_source": "user_series_confirmation"}}"#,
    )
    .await;
}

#[tokio::test]
async fn cbl_overlap_decision_outside_the_pinned_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad overlap",
        "INSERT INTO public.cbl_adoption_receipts
           (id, user_id, cbl_source_list_id, request_fingerprint, created_at,
            response_json)
         VALUES (764860, 764800, 764831, 'fp', NOW(), $1::text::jsonb)",
        r#"{"overlap_decisions": [{"overlap_id": "ov-1"}]}"#,
    )
    .await;
}
