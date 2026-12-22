//! #7405 release-sync run records: one durable row per cron invocation and
//! the newest row exposed by `GET /api/v2/releases/sync/status`.

use super::*;
use crate::{config::Config, test_support::DB_LOCK};
use axum::http::StatusCode;
use serde_json::Value;
use std::sync::Arc;

const RUN_USER_ID: i32 = 7_410;
const RUN_LIST_ID: i32 = 8_410;
const RUN_THREAD_ID: i32 = 9_410;
const RUN_IDENTITY_ID: i32 = 10_410;
const RUN_SOURCE_ID: i32 = 11_410;
const RUN_SECRET: &str = "a-very-secret-value";

async fn test_state() -> Arc<AppState> {
    let url = crate::test_support::database_url().await;
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-reading-plan-sync-test".into()),
        "RUST_ROLL_POOL_SIZE" => Some("2".to_string()),
        _ => None,
    })
    .expect("release-sync run record test config");
    Arc::new(AppState::new(config).expect("release-sync run record test state"))
}

fn cron_headers(secret: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        "authorization",
        HeaderValue::from_str(&format!("Bearer {secret}")).expect("valid header"),
    );
    headers
}

async fn seed_cron_owner(connection: &deadpool_postgres::Client) {
    connection
        .batch_execute(&format!(
            "INSERT INTO users (id, username) VALUES ({RUN_USER_ID}, 'run-record-owner');
             INSERT INTO custom_cbl_lists
               (id, user_id, name, mode, created_at, updated_at)
             VALUES ({RUN_LIST_ID}, {RUN_USER_ID}, 'Run record list', 'loose', NOW(), NOW());
             INSERT INTO threads
               (id, title, issues_remaining, queue_position, status, user_id, created_at)
             VALUES ({RUN_THREAD_ID}, 'Run record thread', 0, 1, 'active', {RUN_USER_ID}, NOW());
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ({RUN_IDENTITY_ID}, 'comicvine', 'series', '4050-7410', '{{}}'::json, NOW(), NOW());
             INSERT INTO thread_release_follows
               (id, append_list_id, thread_id, external_identity_id, enabled, created_at, updated_at)
             VALUES ({RUN_SOURCE_ID}, {RUN_LIST_ID}, {RUN_THREAD_ID}, {RUN_IDENTITY_ID}, TRUE, NOW(), NOW());"
        ))
        .await
        .expect("seed cron owner");
}

async fn response_payload(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 2_000_000)
        .await
        .expect("response body");
    serde_json::from_slice(&bytes).expect("json payload")
}

#[tokio::test]
async fn scheduled_run_writes_one_row_and_status_reports_the_latest_run() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    seed_cron_owner(&connection).await;
    drop(connection);

    // No provider key in tests: the owner's source fails, so the run is a
    // non-2xx report and must still leave one durable row.
    let response = run_scheduled_release_sync(
        &state,
        &cron_headers(RUN_SECRET),
        Some(RUN_SECRET),
        CRON_MAX_DURATION,
    )
    .await
    .expect("scheduled sync response");
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let payload = response_payload(response).await;
    assert_eq!(payload["status"], "completed");
    assert_eq!(payload["success"], false);

    let connection = crate::db::checkout(&state).await.expect("row connection");
    let rows = connection
        .query(
            "SELECT status, success, users_total, users_processed, failed_sources, failures::text \
             FROM release_sync_runs ORDER BY id",
            &[],
        )
        .await
        .expect("run rows");
    assert_eq!(rows.len(), 1, "one cron invocation writes one row");
    assert_eq!(rows[0].get::<_, String>(0), "completed");
    assert!(!rows[0].get::<_, bool>(1));
    assert_eq!(rows[0].get::<_, i32>(2), 1);
    assert_eq!(rows[0].get::<_, i32>(3), 1);
    assert_eq!(rows[0].get::<_, i64>(4), 1);
    let failures: Value =
        serde_json::from_str(&rows[0].get::<_, String>(5)).expect("stored failures json");
    assert_eq!(failures.as_array().expect("failures array").len(), 1);
    assert_eq!(failures[0]["source_id"], RUN_SOURCE_ID);
    drop(connection);

    let Json(status) = get_sync_status(
        State(state.clone()),
        AuthenticatedUser::for_test(RUN_USER_ID),
    )
    .await
    .expect("get sync status");
    let last = status.last_run.expect("latest run");
    assert_eq!(last.status, "completed");
    assert!(!last.success);
    assert_eq!(last.users_total, 1);
    assert_eq!(last.users_processed, 1);
    assert_eq!(last.failed_sources, 1);
    assert_eq!(last.failures.len(), 1);
    assert!(!last.started_at.is_empty());
    assert!(!last.finished_at.is_empty());
    assert!(last.duration_ms >= 0);

    // A newer, successful run (no enabled follows left) becomes the latest row.
    let connection = crate::db::checkout(&state)
        .await
        .expect("update connection");
    connection
        .execute("UPDATE thread_release_follows SET enabled = FALSE", &[])
        .await
        .expect("disable follow");
    drop(connection);
    let response = run_scheduled_release_sync(
        &state,
        &cron_headers(RUN_SECRET),
        Some(RUN_SECRET),
        CRON_MAX_DURATION,
    )
    .await
    .expect("second scheduled sync response");
    assert_eq!(response.status(), StatusCode::OK);
    let Json(status) = get_sync_status(
        State(state.clone()),
        AuthenticatedUser::for_test(RUN_USER_ID),
    )
    .await
    .expect("get sync status after second run");
    let last = status.last_run.expect("latest run after second run");
    assert_eq!(last.status, "completed");
    assert!(last.success);
    assert_eq!(last.users_total, 0);
    let connection = crate::db::checkout(&state).await.expect("count connection");
    let count: i64 = connection
        .query_one("SELECT count(*) FROM release_sync_runs", &[])
        .await
        .expect("run count")
        .get(0);
    assert_eq!(count, 2);
}

#[tokio::test]
async fn already_running_invocation_is_recorded_and_stays_2xx() {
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
        &cron_headers(RUN_SECRET),
        Some(RUN_SECRET),
        CRON_MAX_DURATION,
    )
    .await
    .expect("scheduled sync response");
    assert_eq!(response.status(), StatusCode::OK);
    let payload = response_payload(response).await;
    assert_eq!(payload["status"], "already_running");
    assert_eq!(payload["success"], true);
    transaction.rollback().await.expect("release lock");
    drop(holder);

    let connection = crate::db::checkout(&state).await.expect("row connection");
    let rows = connection
        .query(
            "SELECT status, success FROM release_sync_runs ORDER BY id",
            &[],
        )
        .await
        .expect("run rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get::<_, String>(0), "already_running");
    assert!(rows[0].get::<_, bool>(1));
    drop(connection);

    let Json(status) = get_sync_status(
        State(state.clone()),
        AuthenticatedUser::for_test(RUN_USER_ID),
    )
    .await
    .expect("get sync status");
    let last = status.last_run.expect("already_running row exposed");
    assert_eq!(last.status, "already_running");
    assert!(last.success);
}

#[tokio::test]
async fn persist_run_dual_writes_typed_failures_and_reads_them_back_in_order() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    seed_cron_owner(&connection).await;
    drop(connection);

    let started = Utc::now();
    let finished = started + chrono::Duration::seconds(5);
    let mut report = ScheduledSyncReport::new("completed", "2026-12-20".to_string(), 1);
    report.failures.push(SourceSyncFailure {
        source_id: RUN_SOURCE_ID,
        reading_list_id: Some(RUN_LIST_ID),
        thread_id: RUN_THREAD_ID,
        volume_id: 4050,
        error: "first source failed".to_string(),
    });
    report.failures.push(SourceSyncFailure {
        source_id: RUN_SOURCE_ID,
        reading_list_id: None,
        thread_id: RUN_THREAD_ID,
        volume_id: -1,
        error: "second source failed".to_string(),
    });
    report.user_failures.push(ScheduledUserFailure {
        user_id: RUN_USER_ID,
        error: "owner failed".to_string(),
    });
    persist_run(&state, started, finished, &report)
        .await
        .expect("persist run");

    let connection = crate::db::checkout(&state).await.expect("row connection");
    let run = connection
        .query_one(
            "SELECT id, failures::text, user_failures::text FROM release_sync_runs",
            &[],
        )
        .await
        .expect("run row");
    let run_id: i64 = run.get(0);
    let legacy_failures: Value =
        serde_json::from_str(&run.get::<_, String>(1)).expect("legacy failures json");
    let legacy_user_failures: Value =
        serde_json::from_str(&run.get::<_, String>(2)).expect("legacy user failures json");
    assert_eq!(
        legacy_failures.as_array().expect("failures array").len(),
        2,
        "the old JSON column is still written"
    );
    assert_eq!(
        legacy_user_failures
            .as_array()
            .expect("user failures array")
            .len(),
        1,
        "the old user JSON column is still written"
    );

    let typed = connection
        .query(
            "SELECT kind, ordinal, source_id, reading_list_id, thread_id, volume_id, user_id, \
                    message \
             FROM release_sync_run_failures WHERE run_id = $1 ORDER BY kind, ordinal",
            &[&run_id],
        )
        .await
        .expect("typed failures");
    assert_eq!(typed.len(), 3);
    assert_eq!(typed[0].get::<_, String>("kind"), "source");
    assert_eq!(typed[0].get::<_, i32>("ordinal"), 1);
    assert_eq!(typed[0].get::<_, i32>("source_id"), RUN_SOURCE_ID);
    assert_eq!(
        typed[0].get::<_, Option<i32>>("reading_list_id"),
        Some(RUN_LIST_ID)
    );
    assert_eq!(typed[0].get::<_, i32>("thread_id"), RUN_THREAD_ID);
    assert_eq!(typed[0].get::<_, i32>("volume_id"), 4050);
    assert_eq!(typed[0].get::<_, Option<i32>>("user_id"), None);
    assert_eq!(typed[1].get::<_, String>("kind"), "source");
    assert_eq!(typed[1].get::<_, i32>("ordinal"), 2);
    assert_eq!(typed[1].get::<_, Option<i32>>("reading_list_id"), None);
    assert_eq!(typed[1].get::<_, i32>("volume_id"), -1);
    assert_eq!(typed[2].get::<_, String>("kind"), "user");
    assert_eq!(typed[2].get::<_, i32>("ordinal"), 1);
    assert_eq!(typed[2].get::<_, Option<i32>>("user_id"), Some(RUN_USER_ID));

    let latest = load_latest_run(&connection)
        .await
        .expect("load latest")
        .expect("latest run");
    assert_eq!(latest.failures.len(), 2);
    assert_eq!(latest.failures[0].source_id, RUN_SOURCE_ID);
    assert_eq!(latest.failures[0].reading_list_id, Some(RUN_LIST_ID));
    assert_eq!(latest.failures[0].thread_id, RUN_THREAD_ID);
    assert_eq!(latest.failures[0].volume_id, 4050);
    assert_eq!(latest.failures[0].error, "first source failed");
    assert_eq!(latest.failures[1].reading_list_id, None);
    assert_eq!(latest.failures[1].volume_id, -1);
    assert_eq!(latest.failures[1].error, "second source failed");
    assert_eq!(latest.user_failures.len(), 1);
    assert_eq!(latest.user_failures[0].user_id, RUN_USER_ID);
    assert_eq!(latest.user_failures[0].error, "owner failed");
    drop(connection);
}

#[tokio::test]
async fn status_has_no_last_run_before_the_first_recorded_cron() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("user connection");
    connection
        .execute(
            "INSERT INTO users (id, username) VALUES ($1, $2)",
            &[&RUN_USER_ID, &"no-run-yet"],
        )
        .await
        .expect("seed user");
    drop(connection);

    let Json(status) = get_sync_status(
        State(state.clone()),
        AuthenticatedUser::for_test(RUN_USER_ID),
    )
    .await
    .expect("get sync status");
    assert!(status.last_run.is_none());
}

#[tokio::test]
async fn neither_successful_cron_path_returns_2xx_when_its_record_cannot_be_saved() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;

    // Shadow just the run journal on both connections of this test's pool.
    // Other requests, tests and the real journal never see this constraint.
    let first = crate::db::checkout(&state).await.expect("first connection");
    let second = crate::db::checkout(&state)
        .await
        .expect("second connection");
    for connection in [&first, &second] {
        connection
            .batch_execute(
                "CREATE TEMP TABLE release_sync_runs
                 (LIKE public.release_sync_runs INCLUDING DEFAULTS, CHECK (false))",
            )
            .await
            .expect("reject inserts to the session-local journal");
    }
    drop((first, second));

    let headers = cron_headers(RUN_SECRET);
    let invoke =
        || run_scheduled_release_sync(&state, &headers, Some(RUN_SECRET), CRON_MAX_DURATION);
    let error = invoke().await.expect_err("unrecorded completed run");
    assert_eq!(
        error.into_response().status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );

    let mut holder = crate::db::checkout(&state).await.expect("lock holder");
    let transaction = holder.transaction().await.expect("lock transaction");
    transaction
        .query_one(
            "SELECT pg_advisory_xact_lock($1)",
            &[&RELEASE_SYNC_CRON_LOCK_KEY],
        )
        .await
        .expect("hold cron lock");
    let error = invoke()
        .await
        .expect_err("unrecorded already-running result");
    assert_eq!(
        error.into_response().status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
    transaction.rollback().await.expect("release lock");
}
