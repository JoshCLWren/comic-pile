#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Native HTTP regressions for GET /api/v2/reading-lists/issue-candidates.
//!
//! Exercises the mounted router against canonical disposable PostgreSQL rows:
//! FastAPI-compatible 422 validation envelopes (limit bounds, malformed limit,
//! overlong `q`), a valid bounded search, and foreign-owner exclusion.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

struct Fixture {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup() -> Fixture {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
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
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("issue-search-{suffix}");
    let (token, csrf, user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;
    let conn = state.pool.get().await.unwrap();

    const OTHER_USER_ID: i32 = 910001;
    let own_thread_id: i32 = 910101;
    let other_thread_id: i32 = 910102;
    let own_issue_id: i32 = 910201;
    let other_issue_id: i32 = 910202;
    // #7631: a title + number search must resolve "Exiles 53" to this row.
    let exiles_thread_id: i32 = 910103;
    // 910206 is unused by every other fixture: 910203 is inserted by
    // `strict_list_reports_partial_coverage_warnings` into the Saga thread.
    let exiles_issue_id: i32 = 910206;
    conn.batch_execute(&format!(
        "INSERT INTO users (id, username, is_admin, created_at)
         VALUES ({OTHER_USER_ID}, 'issue-search-other', false, NOW());
         INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES ({own_thread_id}, {user_id}, 'Saga', 1, 1, 'active',
                 '[]'::json, false, false, false, NOW()),
                ({other_thread_id}, {OTHER_USER_ID}, 'Saga', 1, 1, 'active',
                 '[]'::json, false, false, false, NOW()),
                ({exiles_thread_id}, {user_id}, 'Exiles', 1, 2, 'active',
                 '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES ({own_issue_id}, {own_thread_id}, '7', 'unread', NOW(), 1),
                ({other_issue_id}, {other_thread_id}, '7', 'unread', NOW(), 1),
                ({exiles_issue_id}, {exiles_thread_id}, '53', 'unread', NOW(), 1);"
    ))
    .await
    .expect("seed issue-search fixture");
    drop(conn);

    Fixture {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

async fn post(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

fn two_hundred_char_q() -> String {
    "a".repeat(200)
}

fn two_hundred_and_one_char_q() -> String {
    "a".repeat(201)
}

#[tokio::test]
async fn valid_bounded_search_returns_only_owned_issues() {
    let fixture = setup().await;

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?q=saga&limit=10",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let issue_ids: Vec<i64> = body
        .as_array()
        .expect("array body")
        .iter()
        .map(|item| item["issue_id"].as_i64().expect("issue_id"))
        .collect();
    assert_eq!(
        issue_ids.len(),
        1,
        "only the caller's issue may surface: {body}"
    );

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?limit=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?limit=100",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn title_and_number_query_matches_series_and_issue() {
    let fixture = setup().await;

    // The space between series and number must be preserved and matched as two
    // tokens: "Exiles 53" is series "Exiles" plus issue 53 (#7631).
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?q=Exiles%2053",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let labels: Vec<(i64, String, String)> = body
        .as_array()
        .expect("array body")
        .iter()
        .map(|item| {
            (
                item["issue_id"].as_i64().expect("issue_id"),
                item["series_name"]
                    .as_str()
                    .expect("series_name")
                    .to_string(),
                item["issue_number"]
                    .as_str()
                    .expect("issue_number")
                    .to_string(),
            )
        })
        .collect();
    assert_eq!(
        labels,
        vec![(910206, "Exiles".to_string(), "53".to_string())],
        "the title + number query must find Exiles #53: {body}"
    );

    // A '#' separator is the same query, not a different one.
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?q=Exiles%20%2353",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().expect("array body").len(), 1, "{body}");
}

#[tokio::test]
async fn limit_zero_and_negative_return_fastapi_422_envelope() {
    let fixture = setup().await;

    for raw in ["0", "-1"] {
        let (status, body) = get(
            &fixture.state,
            &fixture.token,
            &format!("/api/v2/reading-lists/issue-candidates?limit={raw}"),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["detail"][0]["type"], "greater_than_equal");
        assert_eq!(body["detail"][0]["loc"], json!(["query", "limit"]));
        assert_eq!(body["detail"][0]["ctx"], json!({"ge": 1}));
    }
}

#[tokio::test]
async fn limit_above_maximum_returns_fastapi_422_envelope() {
    let fixture = setup().await;

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?limit=101",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["type"], "less_than_equal");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "limit"]));
    assert_eq!(body["detail"][0]["ctx"], json!({"le": 100}));
}

#[tokio::test]
async fn malformed_limit_returns_fastapi_422_envelope() {
    let fixture = setup().await;

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?limit=abc",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["type"], "int_parsing");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "limit"]));

    // Unparsable-but-digit strings overflow i64; Python reports Query(le=100) failures.
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?limit=99999999999999999999999999999",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["type"], "less_than_equal");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "limit"]));
}

#[tokio::test]
async fn overlong_q_returns_fastapi_422_envelope() {
    let fixture = setup().await;

    let q = two_hundred_and_one_char_q();
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        &format!("/api/v2/reading-lists/issue-candidates?q={q}"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["type"], "string_too_long");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "q"]));
    assert_eq!(body["detail"][0]["ctx"], json!({"max_length": 200}));

    let q = two_hundred_char_q();
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        &format!("/api/v2/reading-lists/issue-candidates?q={q}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn combined_failures_report_all_query_errors() {
    let fixture = setup().await;

    let q = two_hundred_and_one_char_q();
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        &format!("/api/v2/reading-lists/issue-candidates?q={q}&limit=0"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let types: Vec<&str> = body["detail"]
        .as_array()
        .expect("detail array")
        .iter()
        .map(|item| item["type"].as_str().expect("error type"))
        .collect();
    assert_eq!(types, vec!["string_too_long", "greater_than_equal"]);
}

async fn put(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("PUT")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

#[tokio::test]
async fn structured_error_details_are_json_objects_not_strings() {
    let fixture = setup().await;

    // A foreign/unowned issue is rejected on v2 create.
    let (status, body) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        "/api/v2/reading-lists",
        json!({"name": "Foreign", "issue_ids": [910202]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"], "Issue not found");
    // One-release compat (#7596): old-tab checkpoint fields are ignored.
    let (status, body) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        "/api/v2/reading-lists",
        json!({
            "name": "Base",
            "issue_ids": [910201]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().expect("list id");
    let (status, body) = put(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        &format!("/api/v2/reading-lists/{list_id}"),
        json!({
            "name": "Legacy checkpoint fields",
            "issue_ids": [910201],
            "checkpoint_issue_ids": [910201],
            "checkpoint_targets": {"910201": [999999]}
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for field in ["is_checkpoint", "checkpoint_target_issue_ids"] {
        assert!(body["entries"][0].get(field).is_none(), "{body}");
    }
}

#[tokio::test]
async fn strict_list_reports_partial_coverage_warnings() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (910203, 910101, '8', 'unread', NOW(), 2)",
        &[],
    )
    .await
    .expect("seed second unread issue in owned thread");
    drop(conn);

    let (status, body) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        "/api/v2/reading-lists",
        json!({
            "name": "Strict partial",
            "mode": "strict",
            "issue_ids": [910201]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let warnings = body["warnings"].as_array().expect("warnings array");
    assert!(
        warnings.iter().any(|value| {
            value.as_str().is_some_and(|text| {
                text.contains("Strict list omits 1 unread Issues from Saga")
                    && text.contains("Saga #8")
            })
        }),
        "expected strict partial-coverage warning: {body}"
    );
}

#[tokio::test]
async fn overlap_decisions_accept_non_numeric_comicvine_volume_keys() {
    let fixture = setup().await;

    let (status, body) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        "/api/v2/reading-lists",
        json!({"name": "Overlap List", "mode": "loose", "issue_ids": []}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().expect("list id") as i32;

    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (930101, {}, 'Alpha Series', 0, 930101, 'active',
                 '[]'::json, false, false, false, NOW()),
                (930102, {}, 'Beta Series', 0, 930102, 'active',
                 '[]'::json, false, false, false, NOW());
         INSERT INTO external_identities
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES (930201, 'comicvine', 'series', 'alpha-vol', '{{}}'::json, NOW(), NOW()),
                (930202, 'comicvine', 'series', 'beta.vol', '{{}}'::json, NOW(), NOW());
         INSERT INTO thread_external_series_mappings
           (id, thread_id, external_identity_id, status, created_at, updated_at)
         VALUES (930301, 930101, 930201, 'confirmed', NOW(), NOW()),
                (930302, 930102, 930202, 'confirmed', NOW(), NOW());",
        fixture.user_id, fixture.user_id
    ))
    .await
    .expect("seed non-numeric volume candidates");
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        &format!("/api/v2/reading-lists/{list_id}/overlap-decisions"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let candidates = body["candidate_volumes"]
        .as_array()
        .expect("candidate_volumes array");
    let volume_ids: Vec<_> = candidates
        .iter()
        .filter_map(|candidate| candidate["volume_id"].as_str())
        .collect();
    assert!(
        volume_ids.contains(&"comicvine:alpha-vol"),
        "non-numeric candidate missing: {body}"
    );
    assert!(
        volume_ids.contains(&"comicvine:beta.vol"),
        "dotted non-numeric candidate missing: {body}"
    );

    let expected_updated_at = body["updated_at"].as_str().expect("updated_at").to_owned();
    let (status, body) = send(
        &fixture.state,
        Request::builder()
            .method("PUT")
            .uri(format!("/api/v2/reading-lists/{list_id}/overlap-decisions"))
            .header(header::AUTHORIZATION, format!("Bearer {}", fixture.token))
            .header("x-csrf-token", &fixture.csrf)
            .header(header::COOKIE, format!("csrf_token={}", fixture.csrf))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "continuing_volume_id": "comicvine:alpha-vol",
                    "waiting_volume_id": "comicvine:beta.vol",
                    "expected_updated_at": expected_updated_at
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let decisions = body["decisions"].as_array().expect("decisions array");
    assert!(
        decisions.iter().any(|decision| {
            decision["continuing_volume_id"] == json!("comicvine:alpha-vol")
                && decision["waiting_volume_id"] == json!("comicvine:beta.vol")
        }),
        "saved non-numeric overlap decision missing: {body}"
    );
}

#[tokio::test]
async fn issue_search_returns_each_issue_once_and_keeps_same_titled_series_distinct() {
    let fixture = setup().await;
    let user_id = fixture.user_id;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (910301, {user_id}, 'Mutant X', 2, 2, 'active',
                 '[]'::json, false, false, false, NOW()),
                (910302, {user_id}, 'Mutant X', 1, 3, 'active',
                 '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (910311, 910301, '1', 'unread', NOW(), 1),
                (910313, 910301, '2', 'unread', NOW(), 3),
                (910321, 910302, '1', 'unread', NOW(), 1);"
    ))
    .await
    .expect("seed duplicate fixture");
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?q=Mutant%20X%20%231&limit=10",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let pairs: Vec<(i64, i64)> = body
        .as_array()
        .expect("array body")
        .iter()
        .map(|i| {
            (
                i["thread_id"].as_i64().unwrap(),
                i["issue_id"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        vec![(910301, 910311), (910302, 910321)],
        "each canonical issue once; same-titled series stay distinct: {body}"
    );

    // A bounded result must still reach every same-titled series even when the
    // first series has more matching issues than the limit.
    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?q=Mutant%20X&limit=2",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut threads: Vec<i64> = body
        .as_array()
        .expect("array body")
        .iter()
        .map(|i| i["thread_id"].as_i64().unwrap())
        .collect();
    threads.sort();
    assert_eq!(threads, vec![910301, 910302], "{body}");
}

#[tokio::test]
async fn issue_search_returns_exact_owned_cover_and_series_identity() {
    let fixture = setup().await;
    let user_id = fixture.user_id;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (910401, {user_id}, 'Mutant X', 1, 10, 'active',
                 '[]'::json, false, false, false, NOW()),
                (910402, {user_id}, 'Mutant X', 1, 11, 'active',
                 '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (910411, 910401, '1', 'unread', NOW(), 1),
                (910421, 910402, '1', 'unread', NOW(), 1);
         INSERT INTO external_identities
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES (910501, 'comicvine', 'issue', 'cv-1',
                 '{{\"image\":{{\"original_url\":\"https://example.test/mutant-x-910411.jpg\"}}}}'::json,
                 NOW(), NOW());
         INSERT INTO issue_external_identity_mappings
           (id, issue_id, external_identity_id, status, confidence, evidence_json, created_at, updated_at)
         VALUES (910601, 910411, 910501, 'confirmed', 1.0, '{{}}'::json, NOW(), NOW());"
    ))
    .await
    .expect("seed cover search fixture");
    drop(conn);

    let (status, body) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/issue-candidates?q=Mutant%20X%20%231&limit=10",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let results = body.as_array().expect("array body");
    assert_eq!(results.len(), 2, "{body}");

    let with_cover = results
        .iter()
        .find(|item| item["issue_id"] == json!(910411))
        .expect("issue with cover");
    assert_eq!(with_cover["thread_id"], json!(910401));
    assert_eq!(with_cover["series_name"], json!("Mutant X"));
    assert_eq!(with_cover["issue_number"], json!("1"));
    assert_eq!(
        with_cover["cover_image_url"],
        json!("https://example.test/mutant-x-910411.jpg")
    );

    let without_cover = results
        .iter()
        .find(|item| item["issue_id"] == json!(910421))
        .expect("issue without cover");
    assert_eq!(without_cover["thread_id"], json!(910402));
    assert!(
        without_cover["cover_image_url"].is_null(),
        "unmapped issue should have no cover: {without_cover}"
    );
}
