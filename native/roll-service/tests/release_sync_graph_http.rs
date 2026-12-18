#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7230 writer-matrix regressions for release-sync's exclusion and graph
//! guards. Every test mounts the real axum router against the canonical
//! PostgreSQL fixture and drives `POST /api/v2/releases/sync/runs`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const SYNC_THREAD: i32 = 388601;
const HIST_A_THREAD: i32 = 388602;
const HIST_B_THREAD: i32 = 388603;
const SYNC_ISSUE_1: i32 = 388611;
const SYNC_ISSUE_2: i32 = 388612;
const HIST_ISSUE_A: i32 = 388613;
const HIST_ISSUE_B: i32 = 388614;
const SERIES_IDENTITY: i32 = 388621;
const ISSUE_1_IDENTITY: i32 = 388622;
const ISSUE_2_IDENTITY: i32 = 388623;
const EXCLUDED_VOLUME_ISSUE_IDENTITY: i32 = 388624;
const SYNC_LIST: i32 = 388631;
const HIST_LIST: i32 = 388632;
const SYNC_SOURCE: i32 = 388641;
const EXCLUSION_ID: i32 = 388651;
const VOLUME_ID: i32 = 3876;

struct Fixture {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup() -> Fixture {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-release-sync-graph-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("6".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("release-graph-{suffix}");
    let (token, csrf, user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;
    Fixture {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

fn authed_post(path: &str, token: &str, csrf: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header("x-requested-with", "XMLHttpRequest")
        .header("origin", "https://example.com")
        .header("cookie", format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 2_000_000).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, body)
}

async fn sync_request(state: Arc<AppState>, token: String, csrf: String) -> (StatusCode, Value) {
    send(
        &state,
        authed_post(
            "/api/v2/releases/sync/runs",
            &token,
            &csrf,
            json!({"as_of": "2024-02-01T00:00:00Z"}),
        ),
    )
    .await
}

fn set_roster(roster: Value) -> Option<String> {
    let previous = std::env::var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON").ok();
    std::env::set_var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON", roster.to_string());
    previous
}

fn restore_roster(previous: Option<String>) {
    match previous {
        Some(value) => std::env::set_var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON", value),
        None => std::env::remove_var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON"),
    }
}

async fn exec(state: &AppState, sql: &str) {
    state
        .pool
        .get()
        .await
        .unwrap()
        .batch_execute(sql)
        .await
        .unwrap();
}

async fn texts(state: &AppState, sql: &str) -> Vec<String> {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query(sql, &[])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect()
}

/// One strict Reading List, a read #1, its release subscription and the
/// confirmed ComicVine series/issue mappings. `issue_two` optionally seeds a
/// pre-existing #2 at position 1 for the projected-cycle test.
async fn seed_sync_fixture(state: &AppState, user_id: i32, issue_two: bool) {
    let first_position = if issue_two { 2 } else { 1 };
    let issue_two_sql = if issue_two {
        format!(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) \
             VALUES ({SYNC_ISSUE_2}, {SYNC_THREAD}, '2', 'unread', NOW(), 1); \
             INSERT INTO issue_external_identity_mappings \
               (issue_id, external_identity_id, status, evidence_json, created_at, updated_at) \
             VALUES ({SYNC_ISSUE_2}, {ISSUE_2_IDENTITY}, 'confirmed', '{{}}'::json, NOW(), NOW());"
        )
    } else {
        String::new()
    };
    exec(
        state,
        &format!(
            "INSERT INTO threads \
               (id, user_id, title, issues_remaining, queue_position, status, \
                total_issues, next_unread_issue_id, reading_progress, last_rating) \
             VALUES ({SYNC_THREAD}, {user_id}, 'Release sync', 0, 1, 'active', 1, NULL, 'completed', 4.5); \
             INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position) \
             VALUES ({SYNC_ISSUE_1}, {SYNC_THREAD}, '1', 'read', '2024-01-01T00:00:00Z', NOW(), {first_position}); \
             INSERT INTO external_identities \
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ({SERIES_IDENTITY}, 'comicvine', 'series', '4050-{VOLUME_ID}', '{{}}'::json, NOW(), NOW()), \
                    ({ISSUE_1_IDENTITY}, 'comicvine', 'issue', '9101', '{{}}'::json, NOW(), NOW()), \
                    ({ISSUE_2_IDENTITY}, 'comicvine', 'issue', '9102', '{{}}'::json, NOW(), NOW()); \
             INSERT INTO thread_external_series_mappings \
               (thread_id, external_identity_id, status, created_at, updated_at) \
             VALUES ({SYNC_THREAD}, {SERIES_IDENTITY}, 'confirmed', NOW(), NOW()); \
             INSERT INTO issue_external_identity_mappings \
               (issue_id, external_identity_id, status, evidence_json, created_at, updated_at) \
             VALUES ({SYNC_ISSUE_1}, {ISSUE_1_IDENTITY}, 'confirmed', '{{}}'::json, NOW(), NOW()); \
             INSERT INTO custom_cbl_lists \
               (id, user_id, name, description, mode, created_at, updated_at) \
             VALUES ({SYNC_LIST}, {user_id}, 'Release Sync List', NULL, 'strict', NOW(), NOW()); \
             INSERT INTO custom_cbl_entries \
               (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped) \
             VALUES ({SYNC_LIST}, {SYNC_ISSUE_1}, 7, NOW(), FALSE, 'none', FALSE); \
             INSERT INTO reading_plan_release_sources \
               (id, plan_id, custom_cbl_list_id, thread_id, external_identity_id, \
                enabled, created_at, updated_at) \
             VALUES ({SYNC_SOURCE}, NULL, {SYNC_LIST}, {SYNC_THREAD}, {SERIES_IDENTITY}, TRUE, NOW(), NOW()); \
             {issue_two_sql}"
        ),
    )
    .await;
}

/// An unrelated, pre-existing cycle: historical strict list A -> B plus a
/// reader prerequisite B -> A. Release sync must not veto this unrelated cycle.
async fn seed_historical_cycle(state: &AppState, user_id: i32) {
    exec(
        state,
        &format!(
            "INSERT INTO threads \
               (id, user_id, title, issues_remaining, queue_position, status, \
                total_issues, reading_progress) \
             VALUES ({HIST_A_THREAD}, {user_id}, 'Historical A', 1, 2, 'active', 1, 'not_started'), \
                    ({HIST_B_THREAD}, {user_id}, 'Historical B', 1, 3, 'active', 1, 'not_started'); \
             INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) \
             VALUES ({HIST_ISSUE_A}, {HIST_A_THREAD}, '1', 'unread', NOW(), 1), \
                    ({HIST_ISSUE_B}, {HIST_B_THREAD}, '1', 'unread', NOW(), 1); \
             INSERT INTO custom_cbl_lists \
               (id, user_id, name, description, mode, created_at, updated_at) \
             VALUES ({HIST_LIST}, {user_id}, 'Historical Cycle', NULL, 'strict', NOW(), NOW()); \
             INSERT INTO custom_cbl_entries \
               (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped) \
             VALUES ({HIST_LIST}, {HIST_ISSUE_A}, 0, NOW(), FALSE, 'none', FALSE), \
                    ({HIST_LIST}, {HIST_ISSUE_B}, 1, NOW(), FALSE, 'none', FALSE); \
             INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) \
             VALUES ({HIST_ISSUE_B}, {HIST_ISSUE_A}, 'reader', NOW());"
        ),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn release_sync_reloads_exclusions_under_reader_lock() {
    let fixture = setup().await;
    seed_sync_fixture(&fixture.state, fixture.user_id, false).await;
    let previous = set_roster(json!({
        "3876": [
            {"id": "9102", "issue_number": "2", "store_date": "2024-01-02"}
        ]
    }));

    // Hold the reader advisory lock, then start the sync. It must pass its
    // pre-lock exclusion fast check and block on the lock inside its source
    // transaction.
    let mut holder = fixture.state.pool.get().await.unwrap();
    let tx = holder.transaction().await.unwrap();
    tx.execute(
        "SELECT pg_advisory_xact_lock($1, $2)",
        &[&699001_i32, &fixture.user_id],
    )
    .await
    .unwrap();

    let sync_state = fixture.state.clone();
    let token = fixture.token.clone();
    let csrf = fixture.csrf.clone();
    let sync = tokio::spawn(async move { sync_request(sync_state, token, csrf).await });

    let observer = fixture.state.pool.get().await.unwrap();
    let mut waiting = false;
    for _ in 0..1_000_000 {
        let waiters: i64 = observer
            .query_one(
                "SELECT count(*) FROM pg_locks \
                 WHERE locktype = 'advisory' AND NOT granted \
                   AND classid::int = $1 AND objid::int = $2",
                &[&699001_i32, &fixture.user_id],
            )
            .await
            .unwrap()
            .get(0);
        if waiters >= 1 {
            waiting = true;
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(
        waiting,
        "release sync must wait for the per-reader advisory lock before its source writes"
    );

    // Commit a durable volume exclusion (`collection_exclusions`, as written by
    // stop-reading or an explicit collection exclusion; manual Queue shelving
    // writes no such row) while the sync is waiting. The sync's pre-lock
    // exclusion snapshot is now stale.
    let volume_external_id = format!("4050-{VOLUME_ID}");
    tx.execute(
        "INSERT INTO collection_exclusions \
           (id, user_id, provider, external_volume_id, created_at) \
         VALUES ($1, $2, 'comicvine', $3, NOW())",
        &[&EXCLUSION_ID, &fixture.user_id, &volume_external_id],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    drop(observer);
    drop(holder);

    let (status, body) = sync.await.unwrap();
    restore_roster(previous);
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["excluded_sources"], 1, "{body}");
    assert_eq!(body["result"]["skipped_sources"], 1, "{body}");
    assert_eq!(body["result"]["created_issues"], 0, "{body}");
    assert_eq!(
        texts(
            &fixture.state,
            &format!("SELECT count(*)::text FROM issues WHERE thread_id = {SYNC_THREAD}")
        )
        .await,
        vec!["1".to_string()],
        "the concurrently excluded volume must import no issue"
    );
    assert_eq!(
        texts(
            &fixture.state,
            &format!("SELECT count(*)::text FROM custom_cbl_entries WHERE list_id = {SYNC_LIST}")
        )
        .await,
        vec!["1".to_string()],
        "the concurrently excluded volume must append no list entry"
    );
    assert_eq!(
        texts(
            &fixture.state,
            &format!(
                "SELECT (last_synced_at IS NULL)::text FROM reading_plan_release_sources WHERE id = {SYNC_SOURCE}"
            )
        )
        .await,
        vec!["true".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn release_sync_allows_unrelated_historical_cycle_and_refreshes_canonical_blocked() {
    let fixture = setup().await;
    seed_sync_fixture(&fixture.state, fixture.user_id, false).await;
    seed_historical_cycle(&fixture.state, fixture.user_id).await;
    let previous = set_roster(json!({
        "3876": [
            {"id": "9102", "issue_number": "2", "store_date": "2024-01-02"}
        ]
    }));

    let (status, body) =
        sync_request(fixture.state.clone(), fixture.token.clone(), fixture.csrf.clone()).await;
    restore_roster(previous);

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["failed_sources"], 0, "{body}");
    assert_eq!(body["result"]["successful_sources"], 1, "{body}");
    assert_eq!(body["result"]["created_issues"], 1, "{body}");
    assert_eq!(
        texts(
            &fixture.state,
            &format!(
                "SELECT i.issue_number FROM custom_cbl_entries e \
                 JOIN issues i ON i.id = e.issue_id \
                 WHERE e.list_id = {SYNC_LIST} ORDER BY e.position, e.id"
            )
        )
        .await,
        vec!["1".to_string(), "2".to_string()]
    );
    assert_eq!(
        texts(
            &fixture.state,
            &format!(
                "SELECT count(*)::text FROM dependencies \
                 WHERE source_issue_id = {HIST_ISSUE_B} AND target_issue_id = {HIST_ISSUE_A}"
            )
        )
        .await,
        vec!["1".to_string()],
        "the unrelated historical cycle must remain untouched"
    );
    assert_eq!(
        texts(
            &fixture.state,
            &format!(
                "SELECT id::text || ':' || is_blocked::text FROM threads \
                 WHERE id IN ({SYNC_THREAD}, {HIST_A_THREAD}, {HIST_B_THREAD}) ORDER BY id"
            )
        )
        .await,
        vec![
            format!("{SYNC_THREAD}:false"),
            format!("{HIST_A_THREAD}:true"),
            format!("{HIST_B_THREAD}:true"),
        ],
        "canonical containment blocks the historical cycle threads and leaves the healthy synced thread eligible"
    );
    assert_eq!(
        texts(
            &fixture.state,
            &format!(
                "SELECT (last_synced_at IS NOT NULL)::text FROM reading_plan_release_sources WHERE id = {SYNC_SOURCE}"
            )
        )
        .await,
        vec!["true".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn release_sync_rejects_new_cycle_and_rolls_back_source() {
    let fixture = setup().await;
    seed_sync_fixture(&fixture.state, fixture.user_id, true).await;
    // The append creates the strict authored edge #1 -> #2. Seed the explicit
    // reverse prerequisite #2 -> #1 so the projected graph has a hard cycle
    // that the strict authored edge cannot outrank.
    exec(
        &fixture.state,
        &format!(
            "INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) \
             VALUES ({SYNC_ISSUE_2}, {SYNC_ISSUE_1}, 'reader', NOW());"
        ),
    )
    .await;
    let previous = set_roster(json!({
        "3876": [
            {"id": "9101", "issue_number": "1", "store_date": "2024-01-01"},
            {"id": "9102", "issue_number": "2", "store_date": "2024-01-02"}
        ]
    }));

    let (status, body) =
        sync_request(fixture.state.clone(), fixture.token.clone(), fixture.csrf.clone()).await;
    restore_roster(previous);

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["failed_sources"], 1, "{body}");
    assert_eq!(body["result"]["successful_sources"], 0, "{body}");
    assert_eq!(body["result"]["created_issues"], 0, "{body}");
    let failure = body["result"]["failures"][0]["error"].as_str().unwrap();
    assert!(failure.contains("cycle validation failed"), "{body}");
    assert!(failure.contains("Release sync #1"), "{body}");
    assert!(failure.contains("Release sync #2"), "{body}");
    assert!(failure.contains("Release sync #2 --[reader]--> Release sync #1"), "{body}");
    assert!(failure.contains("Nothing was changed."), "{body}");

    assert_eq!(
        texts(
            &fixture.state,
            &format!(
                "SELECT issue_id::text FROM custom_cbl_entries \
                 WHERE list_id = {SYNC_LIST} ORDER BY position"
            )
        )
        .await,
        vec![SYNC_ISSUE_1.to_string()],
        "the cyclic append must roll back"
    );
    assert_eq!(
        texts(
            &fixture.state,
            &format!(
                "SELECT (last_synced_at IS NULL)::text FROM reading_plan_release_sources WHERE id = {SYNC_SOURCE}"
            )
        )
        .await,
        vec!["true".to_string()],
        "a rejected source must not record a successful sync"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn release_sync_mapping_only_change_refreshes_blocked() {
    let fixture = setup().await;
    seed_sync_fixture(&fixture.state, fixture.user_id, true).await;
    // Seed a confirmed-prerequisite blocker into SYNC_ISSUE_2 and a stale
    // blocked flag on its thread. The new ComicVine issue identity carries
    // volume_id metadata (not an issue mapping yet) for the excluded volume,
    // so the sync's mapping-only write turns SYNC_ISSUE_2 into volume-excluded
    // evidence and the canonical refresh must clear the stale blocked flag.
    exec(
        &fixture.state,
        &format!("INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress) VALUES ({HIST_A_THREAD}, {fixture.user_id}, 'Historical A', 1, 2, 'active', 1, 'not_started'); INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES ({HIST_ISSUE_A}, {HIST_A_THREAD}, '1', 'unread', NOW(), 1); INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) VALUES ({HIST_ISSUE_A}, {SYNC_ISSUE_2}, 'reader', NOW()); INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES ({EXCLUDED_VOLUME_ISSUE_IDENTITY}, 'comicvine', 'issue', '9103', '{{\"volume_id\": \"4050-9999\"}}'::json, NOW(), NOW()); INSERT INTO collection_exclusions (id, user_id, provider, external_volume_id, created_at) VALUES ({EXCLUSION_ID}, {fixture.user_id}, 'comicvine', '4050-9999', NOW()); UPDATE threads SET is_blocked = TRUE WHERE id = {SYNC_THREAD};"),
    )
    .await;
    // Future store_date keeps the existing SYNC_ISSUE_2 out of reuse/append;
    // the mapping and identity metadata are still written before the date gate.
    let previous = set_roster(json!({
        "3876": [
            {"id": "9103", "issue_number": "2", "store_date": "2025-01-01"}
        ]
    }));
    let (status, body) =
        sync_request(fixture.state.clone(), fixture.token.clone(), fixture.csrf.clone()).await;
    restore_roster(previous);
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["created_issues"], 0, "{body}");
    assert_eq!(body["result"]["reused_issues"], 0, "{body}");
    assert_eq!(
        body["result"]["future_skips"], 1,
        "the future-dated row must skip reuse/appending after the mapping write: {body}"
    );
    assert_eq!(
        texts(
            &fixture.state,
            &format!(
                "SELECT count(*)::text FROM dependencies \
                 WHERE source_issue_id = {HIST_ISSUE_A} AND target_issue_id = {SYNC_ISSUE_2}"
            )
        )
        .await,
        vec!["1".to_string()],
        "the seeded blocker edge must remain; the volume exclusion is what unblocks the thread"
    );
    let observed = texts(
        &fixture.state,
        &format!("SELECT concat_ws('|', (SELECT is_blocked::text FROM threads WHERE id = {SYNC_THREAD}), (SELECT count(*)::text FROM issues WHERE thread_id = {SYNC_THREAD}), (SELECT count(*)::text FROM custom_cbl_entries WHERE list_id = {SYNC_LIST}), (SELECT count(*)::text FROM issue_external_identity_mappings m JOIN external_identities e ON e.id = m.external_identity_id WHERE m.issue_id = {SYNC_ISSUE_2} AND e.external_id = '9103' AND m.status = 'confirmed' AND e.metadata_json->>'volume_id' = '4050-9999'))"),
    )
    .await;
    assert_eq!(
        observed,
        vec!["false|2|1|1".to_string()],
        "mapping-only volume exclusion refreshes blocked without creating or appending: {body}"
    );
}
