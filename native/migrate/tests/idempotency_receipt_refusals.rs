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

const CATALOG_SEED: &str = "INSERT INTO public.catalog_commit_receipts
   (id, user_id, idempotency_key, endpoint, request_fingerprint,
    response_json, created_at, updated_at)
 VALUES (764850, 764800, 'bad', 'catalog_series_mapping_commit', 'fp',
         $1::text::json, NOW(), NOW())";

const CBL_SEED: &str = "INSERT INTO public.cbl_adoption_receipts
   (id, user_id, cbl_source_list_id, request_fingerprint, created_at,
    response_json)
 VALUES (764860, 764800, 764831, 'fp', NOW(), $1::text::jsonb)";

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
///
/// The server's refusal text is nested, not top-level: `refinery::Error`
/// displays `error applying migration …, db error`, and the
/// `tokio_postgres::Error` beneath it displays only `db error`. The real
/// message lives in the `DbError` at the end of the source chain, so assert on
/// the whole chain (Display and Debug of every cause) and on this case's
/// expected refusal text with its count.
fn error_chain(error: &refinery::Error) -> String {
    let mut text = format!("{error}\n{error:?}");
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        text.push_str(&format!("\n{cause}\n{cause:?}"));
        source = cause.source();
    }
    text
}

async fn assert_malformed_raises(label: &str, seed_sql: &str, payload: &str, expected: &str) {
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
    seed_malformed_base(&client).await;
    client.execute(seed_sql, &[&payload]).await.unwrap();

    let mut runner = refinery::Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let error = runner.run_async(&mut client).await.unwrap_err();
    let chain = error_chain(&error);
    assert!(
        chain.contains("idempotency receipt normalization refused"),
        "{label}: expected the #7648 refusal, got {chain}"
    );
    assert!(
        chain.contains(expected),
        "{label}: expected the refusal {expected:?}, got {chain}"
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
        CATALOG_SEED,
        r#"{"confirmed_issue_ids": ["not-an-id"]}"#,
        "1 catalog issue id elements are not integers",
    )
    .await;
}

#[tokio::test]
async fn catalog_non_object_payload_aborts_the_migration() {
    assert_malformed_raises(
        "non-object catalog payload",
        CATALOG_SEED,
        "[1, 2]",
        "1 catalog_commit_receipts rows hold a non-object response_json",
    )
    .await;
}

#[tokio::test]
async fn catalog_issue_id_list_not_array_aborts_the_migration() {
    assert_malformed_raises(
        "non-array issue list",
        CATALOG_SEED,
        r#"{"confirmed_issue_ids": "not-a-list"}"#,
        "1 catalog issue id lists are not arrays",
    )
    .await;
}

#[tokio::test]
async fn catalog_series_mapping_without_identity_aborts_the_migration() {
    assert_malformed_raises(
        "orphan series",
        CATALOG_SEED,
        r#"{"series_mapping": {"provider": "comicvine",
             "external_id": "missing-series", "status": "confirmed",
             "evidence_source": "user_series_confirmation"}}"#,
        "1 catalog series_mapping objects name no external_identities row",
    )
    .await;
}

#[tokio::test]
async fn catalog_series_mapping_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad series shape",
        CATALOG_SEED,
        r#"{"series_mapping": {"provider": "comicvine",
             "external_id": "4050-7648", "status": "confirmed"}}"#,
        "1 catalog series_mapping objects do not match the pinned shape",
    )
    .await;
}

#[tokio::test]
async fn catalog_cover_outcomes_not_array_aborts_the_migration() {
    assert_malformed_raises(
        "non-array covers",
        CATALOG_SEED,
        r#"{"cover_outcomes": {}}"#,
        "1 catalog cover_outcomes are not arrays",
    )
    .await;
}

#[tokio::test]
async fn catalog_cover_outcome_status_outside_the_check_set_aborts_the_migration() {
    assert_malformed_raises(
        "bad cover status",
        CATALOG_SEED,
        r#"{"cover_outcomes": [{"row_id": "row-x", "issue_id": 764810,
             "thread_id": null, "status": "failed"}]}"#,
        "1 catalog cover_outcomes elements do not match the pinned shape",
    )
    .await;
}

/// An absent reason_code is the writer's canonical encoding for None
/// (cover_persist.rs:56 skips it), but a present value of the wrong type is
/// still outside the pinned shape and must refuse.
#[tokio::test]
async fn catalog_cover_reason_code_outside_the_pinned_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad cover reason",
        CATALOG_SEED,
        r#"{"cover_outcomes": [{"row_id": "row-x", "issue_id": 764810,
             "thread_id": null, "status": "saved", "reason_code": 12}]}"#,
        "1 catalog cover_outcomes elements do not match the pinned shape",
    )
    .await;
}

#[tokio::test]
async fn catalog_refused_rows_not_array_aborts_the_migration() {
    assert_malformed_raises(
        "non-array refused rows",
        CATALOG_SEED,
        r#"{"refused_rows": "not-a-list"}"#,
        "1 catalog refused_rows are not arrays",
    )
    .await;
}

#[tokio::test]
async fn catalog_refused_row_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad refused row",
        CATALOG_SEED,
        r#"{"refused_rows": [{"row_id": "row-x",
             "reason_code": "row_not_applicable"}]}"#,
        "1 catalog refused_rows elements do not match the pinned shape",
    )
    .await;
}

#[tokio::test]
async fn cbl_non_object_payload_aborts_the_migration() {
    assert_malformed_raises(
        "non-object cbl payload",
        CBL_SEED,
        "[1, 2]",
        "1 cbl_adoption_receipts rows hold a non-object response_json",
    )
    .await;
}

#[tokio::test]
async fn cbl_scalar_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad cbl scalar",
        CBL_SEED,
        r#"{"custom_cbl_list_id": "not-an-id", "list_version": 1,
             "name": "Receipt List"}"#,
        "1 cbl response scalars do not match the pinned shape",
    )
    .await;
}

#[tokio::test]
async fn cbl_position_list_not_array_aborts_the_migration() {
    assert_malformed_raises(
        "non-array cbl positions",
        CBL_SEED,
        r#"{"created_positions": "not-a-list"}"#,
        "1 cbl position lists are not arrays",
    )
    .await;
}

#[tokio::test]
async fn cbl_position_element_not_integer_aborts_the_migration() {
    assert_malformed_raises(
        "fractional cbl position",
        CBL_SEED,
        r#"{"created_positions": [1.5]}"#,
        "1 cbl position elements are not integers",
    )
    .await;
}

#[tokio::test]
async fn cbl_overlap_decisions_not_array_aborts_the_migration() {
    assert_malformed_raises(
        "non-array overlap decisions",
        CBL_SEED,
        r#"{"overlap_decisions": "not-a-list"}"#,
        "1 cbl overlap_decisions are not arrays",
    )
    .await;
}

#[tokio::test]
async fn cbl_overlap_decision_outside_the_pinned_shape_aborts_the_migration() {
    assert_malformed_raises(
        "bad overlap",
        CBL_SEED,
        r#"{"overlap_decisions": [{"overlap_id": "ov-1"}]}"#,
        "1 cbl overlap_decisions elements do not match the pinned",
    )
    .await;
}
