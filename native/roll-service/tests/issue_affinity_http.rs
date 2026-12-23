#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP tests for `GET /api/v2/issues/{id}/affinity`
//! (#7023 slice 3). Seeds real rows and drives the mounted router.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{atomic::{AtomicI64, Ordering}, Arc};
use tower::ServiceExt;

#[path = "fixtures/affinity/effective_tags.rs"]
mod effective_tags;
#[path = "fixtures/affinity/feature_groups.rs"]
mod feature_groups;
#[path = "fixtures/affinity/semantic_provider_metadata.rs"]
mod semantic_provider_metadata;
#[path = "fixtures/affinity/tag_backtest.rs"]
mod tag_backtest;
#[path = "fixtures/affinity/tag_policy.rs"]
mod tag_policy;
#[path = "fixtures/affinity/wolverine_65.rs"]
mod wolverine_65;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

static NEXT_SYNTHETIC_COMICVINE_ID: AtomicI64 = AtomicI64::new(900_000_000_000_000);

async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
}

type Conn = deadpool_postgres::Object;

async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, \
         manual_creator_credits) VALUES ($1, 0, 1, 'active', $2, '[]'::jsonb) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn metadata_identity(conn: &Conn, issue_id: i32, external_id: &str, metadata: Value) -> i32 {
    // The typed ComicVine normalizer accepts the numeric provider-id forms
    // used in production. Keep readable synthetic labels at the call sites,
    // but materialize them as valid ids so these HTTP fixtures exercise the
    // same typed-table path as real identities.
    let external_id = external_id
        .parse::<i64>()
        .map(|_| external_id.to_owned())
        .unwrap_or_else(|_| {
            let _ = issue_id;
            NEXT_SYNTHETIC_COMICVINE_ID
                .fetch_add(1, Ordering::Relaxed)
                .to_string()
        });
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &metadata],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
    identity
}

async fn credit_identity(conn: &Conn, issue_id: i32, external_id: &str, credits: Value) -> i32 {
    metadata_identity(
        conn,
        issue_id,
        external_id,
        json!({"creator_credits": credits}),
    )
    .await
}

async fn map_identity(conn: &Conn, issue_id: i32, identity_id: i32) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity_id],
    )
    .await
    .unwrap();
}

async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', NOW(), $1, $2, $3, $4)",
        &[&thread_id, &issue_id, &rating, &user_id],
    )
    .await
    .unwrap();
}

fn credit(id: i64, name: &str, role: &str) -> Value {
    json!({"id": id, "name": name, "role": role})
}

async fn get_affinity(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    issue_id: i32,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("GET")
        .uri(format!("/api/v2/issues/{issue_id}/affinity"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn seed_rated_writer(conn: &Conn, user_id: i32, thread_id: i32, ratings: &[f64]) -> Vec<i32> {
    let mut ids = Vec::new();
    for (index, rating) in ratings.iter().enumerate() {
        let id = issue(
            conn,
            thread_id,
            &format!("{}", index + 1),
            index as i32 + 1,
            "read",
        )
        .await;
        credit_identity(
            conn,
            id,
            &format!("cv-w{user_id}-{index}-{}", unique_suffix()),
            json!([credit(100, "Writer One", "writer")]),
        )
        .await;
        rate(conn, user_id, thread_id, id, *rating).await;
        ids.push(id);
    }
    ids
}

fn approx(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

#[tokio::test]
async fn happy_path_estimate_contributions_and_coverage() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-happy").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series A").await;
    seed_rated_writer(&conn, user_id, thread_id, &[5.0, 5.0, 4.0]).await;
    let bare = issue(&conn, thread_id, "4", 4, "read").await;
    rate(&conn, user_id, thread_id, bare, 3.0).await;
    let target = issue(&conn, thread_id, "5", 5, "unread").await;
    credit_identity(
        &conn,
        target,
        &format!("cv-target-{}", unique_suffix()),
        json!([
            credit(100, "Writer One", "writer"),
            credit(300, "Cover Artist", "cover")
        ]),
    )
    .await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["issue_id"], target);
    assert_eq!(body["status"], "ready");
    // Default config shrinkage 8: mean 4.25, writer effect 1.25/(3+8).
    approx(body["estimate"].as_f64().unwrap(), 4.25 + 1.25 / 11.0);
    approx(body["personal_mean"].as_f64().unwrap(), 4.25);
    assert_eq!(body["matching_evidence_issues"], 3);
    assert_eq!(body["known_feature_count"], 1);
    assert_eq!(body["target_feature_count"], 2);
    approx(body["coverage"].as_f64().unwrap(), 0.5);
    assert_eq!(body["history_rows"], 4);
    assert_eq!(body["model"], "fallback_equal_namespaces");
    assert_eq!(body["backtest"]["status"], "insufficient_history");
    assert_eq!(body["backtest"]["validation_half_step_mae"], Value::Null);
    assert_eq!(body["backtest"]["validation_coverage"], Value::Null);
    assert_eq!(
        body["backtest"]["series_grouped"]["status"],
        "insufficient_history"
    );
    assert_eq!(
        body["backtest"]["series_grouped"]["test_half_step_mae"],
        Value::Null
    );
    let contributions = body["contributions"].as_array().unwrap();
    assert_eq!(contributions.len(), 1);
    assert_eq!(contributions[0]["namespace"], "creator:writer");
    assert_eq!(contributions[0]["stable_id"], "100");
    let sum: f64 = contributions
        .iter()
        .map(|c| c["contribution"].as_f64().unwrap())
        .sum();
    approx(
        body["personal_mean"].as_f64().unwrap() + sum,
        body["estimate"].as_f64().unwrap(),
    );
}

#[tokio::test]
async fn completed_backtest_exposes_half_step_error_and_coverage() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-backtest").await;
    let conn = state.pool.get().await.unwrap();
    let ratings: Vec<f64> = (0..20).map(|i| 1.0 + (i % 5) as f64).collect();
    let mut last_thread = 0;
    for chunk in ratings.chunks(7) {
        last_thread = thread(&conn, user_id, "Series Backtest").await;
        seed_rated_writer(&conn, user_id, last_thread, chunk).await;
    }
    // Spread rate timestamps so the chronological split has three folds.
    conn.execute(
        "UPDATE events SET timestamp = timestamp + (issue_id % 20) * interval '1 hour' \
         WHERE user_id = $1 AND type = 'rate'",
        &[&user_id],
    )
    .await
    .unwrap();
    let target = issue(&conn, last_thread, "99", 99, "unread").await;
    credit_identity(
        &conn,
        target,
        &format!("cv-backtest-{}", unique_suffix()),
        json!([credit(100, "Writer One", "writer")]),
    )
    .await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let backtest = &body["backtest"];
    assert_eq!(backtest["status"], "completed", "{body:?}");
    assert!(backtest["validation_half_step_mae"].is_number());
    assert!(backtest["test_half_step_mae"].is_number());
    assert_eq!(backtest["validation_coverage"], 1.0);
    assert_eq!(backtest["test_coverage"], 1.0);
    let grouped = &backtest["series_grouped"];
    assert_eq!(grouped["status"], "completed");
    assert!(grouped["validation_half_step_mae"].is_number());
    assert!(grouped["test_half_step_mae"].is_number());
    assert_eq!(grouped["validation_coverage"], 1.0);
    assert_eq!(grouped["test_coverage"], 1.0);
}

#[tokio::test]
async fn insufficient_history_is_typed_200_not_error() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-empty").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series B").await;
    let target = issue(&conn, thread_id, "1", 1, "unread").await;
    credit_identity(
        &conn,
        target,
        &format!("cv-b-{}", unique_suffix()),
        json!([credit(100, "Writer One", "writer")]),
    )
    .await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "insufficient_history");
    // Binding owner decision: every successful owned-target lookup has a
    // numeric estimate; without usable history the value is the explicit
    // 3.5 default.
    assert_eq!(body["estimate"], json!(3.5));
    assert_eq!(body["personal_mean"], Value::Null);
    assert_eq!(body["history_rows"], 0);
}

#[tokio::test]
async fn insufficient_evidence_is_typed_200_not_error() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-sparse").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series C").await;
    seed_rated_writer(&conn, user_id, thread_id, &[5.0, 5.0, 5.0]).await;
    let target = issue(&conn, thread_id, "9", 9, "unread").await;
    credit_identity(
        &conn,
        target,
        &format!("cv-c-{}", unique_suffix()),
        json!([credit(999, "Other Writer", "writer")]),
    )
    .await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "insufficient_evidence");
    assert_eq!(body["estimate"], json!(3.5));
    assert_eq!(body["matching_evidence_issues"], 0);
    assert_eq!(body["known_feature_count"], 0);
}

#[tokio::test]
async fn foreign_and_nonexistent_targets_share_one_404() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-owner").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series D").await;
    let foreign_target = issue(&conn, thread_id, "1", 1, "unread").await;
    drop(conn);

    // A second reader (same state, no reset) asks for the first
    // reader's issue: same 404 as a nonexistent id, no existence leak.
    let other_name = format!(
        "affinity-foreign-{}-{}",
        std::process::id(),
        unique_suffix()
    );
    let (token2, csrf2, _other) = register_user(&state, &other_name).await;
    let (foreign_status, foreign_body) =
        get_affinity(&state, &token2, &csrf2, foreign_target).await;
    let (missing_status, missing_body) = get_affinity(&state, &token2, &csrf2, i32::MAX).await;
    assert_eq!(foreign_status, StatusCode::NOT_FOUND, "{foreign_body:?}");
    assert_eq!(missing_status, StatusCode::NOT_FOUND, "{missing_body:?}");
    assert_eq!(foreign_body, missing_body);

    // The owner herself gets a typed 200 for the same issue.
    let (own_status, _) = get_affinity(&state, &token, &csrf, foreign_target).await;
    assert_eq!(own_status, StatusCode::OK);
}

#[tokio::test]
async fn unauthenticated_request_is_401() {
    let (state, _token, _csrf, _user, _guard) = setup_user("affinity-anon").await;
    let request = Request::builder()
        .method("GET")
        .uri("/api/v2/issues/1/affinity")
        .body(Body::empty())
        .unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn legacy_person_credits_shape_matches_target_and_rated_history() {
    // Wolverine #65 production shape: normalized arrays are empty while the
    // provider-shaped person_credits carry stable ids and combined roles.
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-legacy").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Wolverine").await;
    for (index, rating) in [5.0, 5.0, 4.0, 4.0].into_iter().enumerate() {
        let id = issue(
            &conn,
            thread_id,
            &format!("{}", index + 1),
            index as i32 + 1,
            "read",
        )
        .await;
        let metadata = json!({
            "creator_credits": [],
            "characters": [],
            "teams": [],
            "person_credits": [
                {"id": 12272, "name": "Larry Hama", "role": "writer"},
                {"id": 3267, "name": "Mark Texeira", "role": "penciller, inker"},
                {"id": 12272, "name": "Larry Hama", "role": "writer"}
            ],
            "raw_provider_payload": {"person_credits": []}
        });
        metadata_identity(
            &conn,
            id,
            &format!("cv-legacy-{user_id}-{index}-{}", unique_suffix()),
            metadata,
        )
        .await;
        rate(&conn, user_id, thread_id, id, rating).await;
    }
    let target = issue(&conn, thread_id, "65", 65, "unread").await;
    metadata_identity(
        &conn,
        target,
        &format!("cv-wolverine-65-{}", unique_suffix()),
        json!({
            "creator_credits": [{"id": 3267, "name": "Mark Texeira"}],
            "characters": [],
            "teams": [],
            "person_credits": [
                {"id": "12272", "name": "Larry Hama", "role": "writer"},
                {"id": 3267, "name": "Mark Texeira", "role": "penciller, inker, Cover Artist"},
                {"id": 25538, "name": "Marie Javins", "role": "colorist"},
                {"id": 40985, "name": "Bob Harras", "role": "editor"},
                {"id": 12272, "name": "Larry Hama", "role": "writer"},
                {"id": "not-an-id", "name": "Malformed", "role": "writer"},
                {"id": 7, "name": "   ", "role": "writer"},
                null
            ],
            "character_credits": [{"id": 1, "name": "Wolverine"}]
        }),
    )
    .await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "ready");
    assert_eq!(body["matching_evidence_issues"], 4);
    // Target: Hama writer, Texeira cover/inker/penciler, Javins colorist,
    // Harras editor, plus Wolverine as a character feature from
    // character_credits (#7168; unknown in this history, so it adds no
    // contribution). Duplicates and malformed entries add no features.
    assert_eq!(body["target_feature_count"], 7);
    assert!(body["estimate"].as_f64().is_some());
    let contributions = body["contributions"].as_array().unwrap();
    assert!(contributions.iter().any(|c| {
        c["namespace"] == "creator:writer"
            && c["stable_id"] == "12272"
            && c["display_label"] == "Larry Hama"
    }));
    assert!(contributions
        .iter()
        .any(|c| { c["namespace"] == "creator:penciler" && c["stable_id"] == "3267" }));
    assert!(!contributions.iter().any(|c| c["stable_id"] == "7"));
}

#[tokio::test]
async fn suppressed_duplicate_target_resolves_to_canonical() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-dup").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series E").await;
    seed_rated_writer(&conn, user_id, thread_id, &[5.0, 5.0, 4.0]).await;
    let canonical = issue(&conn, thread_id, "5", 5, "unread").await;
    let dup_thread = thread(&conn, user_id, "Series E Dup").await;
    let duplicate = issue(&conn, dup_thread, "5", 1, "unread").await;
    let identity = credit_identity(
        &conn,
        canonical,
        &format!("cv-dup-{}", unique_suffix()),
        json!([credit(100, "Writer One", "writer")]),
    )
    .await;
    map_identity(&conn, duplicate, identity).await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, duplicate).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["issue_id"], canonical);
    assert_eq!(body["status"], "ready");
}
