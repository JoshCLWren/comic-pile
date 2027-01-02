//! #7405 release-sync run budget: per-source stamping and deadline deferral.

use super::*;
use crate::{config::Config, test_support::DB_LOCK};
use axum::http::StatusCode;
use serde_json::Value;
use std::sync::Arc;

async fn test_state() -> Arc<AppState> {
    let url = crate::test_support::database_url().await;
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-release-sync-test".into()),
        "RUST_ROLL_POOL_SIZE" => Some("2".to_string()),
        _ => None,
    })
    .expect("release-sync budget test config");
    Arc::new(AppState::new(config).expect("release-sync budget test state"))
}

fn as_of() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2024-02-01T00:00:00Z")
        .expect("release boundary")
        .with_timezone(&Utc)
}

const TWO_VOLUME_USER_ID: i32 = 7_405;
const TWO_VOLUME_FIRST_SOURCE: i32 = 74_051;
const TWO_VOLUME_SECOND_SOURCE: i32 = 74_052;

/// One owner following two volumes (7_4051 and 7_4052) from two threads
/// in one list, so per-source isolation is observable.
async fn seed_two_volume_owner(connection: &deadpool_postgres::Client) {
    let user_id = TWO_VOLUME_USER_ID;
    connection
        .batch_execute(&format!(
            "INSERT INTO users (id, username) VALUES ({user_id}, 'two-volume-owner');
             INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
             VALUES (740500, {user_id}, 'Two volumes', 'loose', NOW(), NOW());
             INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id, created_at)
             VALUES (740501, 'First', 0, 1, 'active', {user_id}, NOW()),
                    (740502, 'Second', 0, 2, 'active', {user_id}, NOW());
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (740511, 'comicvine', 'series', '4050-74051', '{{}}'::json, NOW(), NOW()),
                    (740512, 'comicvine', 'series', '4050-74052', '{{}}'::json, NOW(), NOW());
             INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
             VALUES (740501, 740511, 'confirmed', 'test', 1.0, NOW(), NOW()),
                    (740502, 740512, 'confirmed', 'test', 1.0, NOW(), NOW());
             INSERT INTO thread_release_follows
               (id, append_list_id, thread_id, external_identity_id, enabled, created_at, updated_at)
             VALUES ({TWO_VOLUME_FIRST_SOURCE}, 740500, 740501, 740511, TRUE, NOW(), NOW()),
                    ({TWO_VOLUME_SECOND_SOURCE}, 740500, 740502, 740512, TRUE, NOW(), NOW());"
        ))
        .await
        .expect("seed two-volume owner");
}

async fn synced_sources(state: &Arc<AppState>) -> Vec<i32> {
    let connection = crate::db::checkout(state).await.expect("stamp connection");
    connection
        .query(
            "SELECT id FROM thread_release_follows \
             WHERE last_synced_at IS NOT NULL ORDER BY id",
            &[],
        )
        .await
        .expect("stamped sources")
        .iter()
        .map(|row| row.get(0))
        .collect()
}

#[tokio::test]
async fn each_source_is_stamped_on_its_own_when_another_volume_fails() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    seed_two_volume_owner(&connection).await;
    drop(connection);

    let report = sync_released_issues_for_user_with_rosters(
        &state,
        TWO_VOLUME_USER_ID,
        as_of(),
        Some(serde_json::json!({"74051": [], "_fail_74052": "provider down"})),
    )
    .await
    .expect("two-volume sync");

    assert_eq!(report.successful_sources, 1);
    assert_eq!(report.failed_sources, 1);
    assert!(!report.truncated);
    assert!(
        !report.succeeded(),
        "a failed source is not a successful run"
    );
    assert_eq!(report.failures[0].source_id, TWO_VOLUME_SECOND_SOURCE);
    assert_eq!(
        synced_sources(&state).await,
        vec![TWO_VOLUME_FIRST_SOURCE],
        "only the source whose work committed is stamped"
    );
}

#[tokio::test]
async fn sources_run_least_recently_synced_first() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    seed_two_volume_owner(&connection).await;
    // The second-created source is the stale one, so it must run first.
    connection
        .execute(
            "UPDATE thread_release_follows SET last_synced_at = CASE id \
               WHEN $1 THEN NOW() ELSE NOW() - INTERVAL '1 day' END",
            &[&TWO_VOLUME_FIRST_SOURCE],
        )
        .await
        .expect("age the second source");
    drop(connection);

    let report = sync_released_issues_for_user_with_rosters(
        &state,
        TWO_VOLUME_USER_ID,
        as_of(),
        Some(serde_json::json!({"_fail_74051": "first down", "_fail_74052": "second down"})),
    )
    .await
    .expect("ordered sync");

    let order: Vec<i32> = report.failures.iter().map(|f| f.source_id).collect();
    assert_eq!(
        order,
        vec![TWO_VOLUME_SECOND_SOURCE, TWO_VOLUME_FIRST_SOURCE]
    );
}

#[tokio::test]
async fn an_expired_deadline_defers_every_source_and_stamps_none() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    seed_two_volume_owner(&connection).await;
    drop(connection);

    let report = sync_released_issues_for_user_until(
        &state,
        TWO_VOLUME_USER_ID,
        as_of(),
        Some(serde_json::json!({"74051": [], "74052": []})),
        Some(Instant::now()),
        false,
    )
    .await
    .expect("deadline sync");

    assert!(report.truncated);
    assert_eq!(report.deferred_sources, 2);
    assert_eq!(report.checked_sources, 0);
    assert!(!report.succeeded());
    assert!(report_message(&report).contains("2 sources deferred"));
    assert!(synced_sources(&state).await.is_empty());
}

fn cron_headers(secret: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {secret}")).expect("valid header"),
    );
    headers
}

async fn seed_cron_owner(connection: &deadpool_postgres::Client, user_id: i32) {
    let list_id = 1_000 + user_id;
    let thread_id = 2_000 + user_id;
    let identity_id = 3_000 + user_id;
    let source_id = 4_000 + user_id;
    let external_id = 7_400 + user_id;
    connection
        .batch_execute(&format!(
            "INSERT INTO users (id, username) VALUES ({user_id}, 'cron-owner-{user_id}');
             INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id, created_at)
             VALUES ({thread_id}, 'Cron thread', 0, 1, 'active', {user_id}, NOW());
             INSERT INTO custom_cbl_lists
               (id, user_id, name, mode, created_at, updated_at)
             VALUES ({list_id}, {user_id}, 'Cron list', 'loose', NOW(), NOW());
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ({identity_id}, 'comicvine', 'series', '4050-{external_id}', '{{}}'::json, NOW(), NOW());
             INSERT INTO thread_release_follows
               (id, append_list_id, thread_id, external_identity_id, enabled, created_at, updated_at)
             VALUES ({source_id}, {list_id}, {thread_id}, {identity_id}, TRUE, NOW(), NOW());"
        ))
        .await
        .expect("seed cron owner");
}

#[tokio::test]
async fn scheduled_sync_processes_every_enabled_owner() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    seed_cron_owner(&connection, 1).await;
    seed_cron_owner(&connection, 2).await;
    drop(connection);

    let response = run_scheduled_release_sync(
        &state,
        &cron_headers("a-very-secret-value"),
        Some("a-very-secret-value"),
        CRON_MAX_DURATION,
    )
    .await
    .expect("scheduled sync response");

    // Tests run without a ComicVine key, so both owners' sources fail.
    // Every owner is still processed, and the run is reported as failed
    // (non-2xx) with the full report in the body (#7405).
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let bytes = axum::body::to_bytes(response.into_body(), 2_000_000)
        .await
        .expect("response body");
    let payload: Value = serde_json::from_slice(&bytes).expect("json payload");
    assert_eq!(payload["status"], "completed");
    assert_eq!(payload["success"], false);
    assert_eq!(payload["result"]["users_total"], 2);
    assert_eq!(payload["result"]["users_processed"], 2);
    assert_eq!(payload["result"]["users_failed"], 0);
    assert_eq!(payload["result"]["failed_sources"], 2);
}

#[tokio::test]
async fn scheduled_sync_already_running_is_a_successful_noop() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let mut holder = crate::db::checkout(&state).await.expect("lock holder");
    let transaction = holder
        .build_transaction()
        .start()
        .await
        .expect("lock transaction");
    let acquired: bool = transaction
        .query_one(
            "SELECT pg_try_advisory_xact_lock($1)",
            &[&RELEASE_SYNC_CRON_LOCK_KEY],
        )
        .await
        .expect("acquire lock")
        .get(0);
    assert!(acquired);

    let response = run_scheduled_release_sync(
        &state,
        &cron_headers("a-very-secret-value"),
        Some("a-very-secret-value"),
        CRON_MAX_DURATION,
    )
    .await
    .expect("scheduled sync response");

    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 2_000_000)
        .await
        .expect("response body");
    let payload: Value = serde_json::from_slice(&bytes).expect("json payload");
    assert_eq!(payload["status"], "already_running");
    assert_eq!(payload["success"], true);
    transaction.rollback().await.expect("release lock");
}

#[tokio::test]
async fn scheduled_sync_reports_truncation_when_budget_exhausted() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    seed_cron_owner(&connection, 1).await;
    seed_cron_owner(&connection, 2).await;
    drop(connection);

    // A zero budget is exhausted at the very first owner check, so the run
    // returns its truncated report (never an opaque 503) and defers every
    // owner. Deferred work is not success, so the status is non-2xx
    // (#7405). This is deterministic — no wall-clock timing is involved.
    let response = run_scheduled_release_sync(
        &state,
        &cron_headers("a-very-secret-value"),
        Some("a-very-secret-value"),
        Duration::ZERO,
    )
    .await
    .expect("scheduled sync response");

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let bytes = axum::body::to_bytes(response.into_body(), 2_000_000)
        .await
        .expect("response body");
    let payload: Value = serde_json::from_slice(&bytes).expect("json payload");
    assert_eq!(payload["status"], "completed");
    assert_eq!(payload["success"], false);
    assert_eq!(payload["result"]["truncated"], true);
    assert_eq!(payload["result"]["users_total"], 2);
    assert_eq!(payload["result"]["users_deferred"], 2);
    assert_eq!(payload["result"]["users_processed"], 0);
    assert_eq!(
        payload["result"]["users_processed"]
            .as_i64()
            .expect("processed count")
            + payload["result"]["users_deferred"]
                .as_i64()
                .expect("deferred count"),
        payload["result"]["users_total"]
            .as_i64()
            .expect("total count")
    );
    assert!(payload["message"]
        .as_str()
        .expect("message")
        .contains("2 users deferred"));
}

/// A thread-only follow (append_list_id NULL, #7406) syncs issues into the
/// thread but must not append to any Reading List. Replaces the deleted
/// detached-legacy-source coverage: a source with no list target is still a
/// valid thread follow, not a dead plan-era row.
#[tokio::test]
async fn thread_only_follow_imports_issues_without_appending_to_any_list() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    let user_id = 7_406;
    connection
        .batch_execute(&format!(
            "INSERT INTO users (id, username) VALUES ({user_id}, 'thread-only-follow');
             INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id, created_at)
             VALUES (740601, 'Saga', 0, 1, 'active', {user_id}, NOW());
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (740611, 'comicvine', 'series', '4050-74061', '{{}}'::json, NOW(), NOW());
             INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
             VALUES (740601, 740611, 'confirmed', 'test', 1.0, NOW(), NOW());
             INSERT INTO thread_release_follows
               (id, append_list_id, thread_id, external_identity_id, enabled, created_at, updated_at)
             VALUES (740651, NULL, 740601, 740611, TRUE, NOW(), NOW());"
        ))
        .await
        .expect("seed thread-only follow");
    drop(connection);

    let report = sync_released_issues_for_user_with_rosters(
        &state,
        user_id,
        as_of(),
        Some(serde_json::json!({
            "74061": [
                {"id": "97001", "issue_number": "1", "store_date": "2024-01-01"},
                {"id": "97002", "issue_number": "2", "store_date": "2024-01-02"}
            ]
        })),
    )
    .await
    .expect("thread-only sync");

    assert_eq!(report.failed_sources, 0);
    assert_eq!(report.successful_sources, 1);
    assert_eq!(report.created_issues, 2);

    let connection = crate::db::checkout(&state)
        .await
        .expect("verify connection");
    let issue_count: i64 = connection
        .query_one(
            "SELECT COUNT(*)::bigint FROM issues WHERE thread_id = 740601",
            &[],
        )
        .await
        .expect("issue count")
        .get(0);
    assert_eq!(issue_count, 2, "issues imported into the followed thread");

    let list_entry_count: i64 = connection
        .query_one("SELECT COUNT(*)::bigint FROM custom_cbl_entries", &[])
        .await
        .expect("list entry count")
        .get(0);
    assert_eq!(
        list_entry_count, 0,
        "thread-only follow must not append to any Reading List"
    );
}

#[test]
fn roster_metadata_keeps_the_exact_volume_id() {
    let row = serde_json::json!({"issue_number": "1", "volume": {"id": 160294, "name": "Batman"}});
    let metadata = super::issue_metadata_from_row(&row);
    assert_eq!(metadata["volume_id"], 160294);
    assert_eq!(metadata["volume_name"], "Batman");
}
