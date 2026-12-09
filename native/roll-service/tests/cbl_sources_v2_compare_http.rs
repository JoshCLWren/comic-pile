#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for `POST /api/v2/cblSources:compare` (#6499).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";
const MIRROR_SOURCE_PATH: &str =
    "/mnt/bigdata/CBL-ReadingLists/DC/Mister Miracle (1989)/Mister Miracle.cbl";
const ISSUE_ID: &str = "4000-123";

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("cbl-compare-{suffix}");
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
        &[&username],
    )
    .await
    .unwrap();
    let token = mint_test_token(&username, &format!("jti-{suffix}"));
    let csrf = format!("csrf-{suffix}");

    seed_catalog(&state).await;
    (state, token, csrf, guard)
}

fn mint_test_token(username: &str, jti: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = jsonwebtoken::EncodingKey::from_secret(
        comicpile_roll_service::test_support::TEST_JWT_SECRET.as_bytes(),
    )
    .unwrap();
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": username, "jti": jti, "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap()
}

async fn seed_catalog(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (1, '{MIRROR_REPOSITORY}', 'rev-1', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (1, 1, '{MIRROR_SOURCE_PATH}', 'Mister Miracle 1989', 5, 'h-mm', 'rev-1', TRUE, NOW(), NOW()),
          (2, 1, 'DC/JLI/JLI.cbl', 'JLI', 10, 'h-jli', 'rev-1', TRUE, NOW(), NOW()),
          (3, 1, 'DC/Archived/Dead.cbl', 'Archived', 1, 'h-dead', 'rev-1', FALSE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (1, 'comicvine', 'issue', '{ISSUE_ID}', '{{}}'::json, NOW(), NOW()),
          (2, 'comicvine', 'series', '4050-9', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (1, 1, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (2, 1, 1, 'Mister Miracle', '2', 1989, 1989, 1, 2, NOW()),
          (3, 2, 0, 'Justice League', '1', 1987, NULL, NULL, NULL, NOW()),
          (4, 3, 0, 'Archived Source', '1', 1987, 1987, 1, 2, NOW());
        "#
    ))
    .await
    .unwrap();
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn post_json(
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
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

async fn get_eligible(state: &Arc<AppState>, token: &str, csrf: &str) -> Value {
    let (status, body) = send(
        state,
        Request::builder()
            .method("GET")
            .uri("/api/v2/roll/eligible-issue-ids")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

#[tokio::test]
async fn compare_ranks_and_validates() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources:compare",
        json!({"comicvine_issue_ids": [ISSUE_ID, "4000-999"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["input_total"], 2);
    assert_eq!(body["comicvine_issue_ids"], json!([ISSUE_ID, "4000-999"]));
    assert!(body["candidates_total"].as_i64().unwrap() >= 1, "{body}");
    let first = &body["candidates"][0];
    assert_eq!(first["list_id"], 1);
    assert_eq!(first["matched_input_count"], 1);
    assert_eq!(first["missing_input_ids"], json!(["4000-999"]));
    // Provenance of the top-ranked candidate is carried into the response
    // (source_path/source_repository are the public mirror-stripped forms).
    assert_eq!(
        first["source_path"],
        json!("DC/Mister Miracle (1989)/Mister Miracle.cbl")
    );
    assert_eq!(
        first["source_repository"],
        json!("JoshCLWren/CBL-ReadingLists")
    );
    assert_eq!(first["revision_sha"], json!("rev-1"));
    // inactive list must not appear
    let ids: Vec<i64> = body["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["list_id"].as_i64().unwrap())
        .collect();
    assert!(!ids.contains(&3), "{body}");

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources:compare?limit=0",
        json!({"comicvine_issue_ids": [ISSUE_ID]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"][0]["loc"], json!(["query", "limit"]));
}

#[tokio::test]
async fn compare_no_matches() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources:compare",
        json!({"comicvine_issue_ids": ["9999-999"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["input_total"], 1);
    assert_eq!(body["candidates_total"], 0);
    assert!(body["candidates"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn compare_large_source_set() {
    let (state, token, csrf, _guard) = setup().await;
    // Seed many additional active lists referencing the same issue.
    let conn = state.pool.get().await.unwrap();
    for i in 0..60 {
        conn.batch_execute(&format!(
            r#"
            INSERT INTO cbl_source_lists (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
            VALUES ({}, 1, 'DC/Extra/{}.cbl', 'Extra {}', 1, 'h', 'rev-1', TRUE, NOW(), NOW());
            INSERT INTO cbl_source_entries (id, list_id, "position", series_name, issue_number, volume_year, publication_year, external_issue_identity_id, external_series_identity_id, created_at)
            VALUES ({}, {}, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW());
            "#,
            1000 + i,
            i,
            i,
            10000 + i,
            1000 + i
        ))
        .await
        .unwrap();
    }
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources:compare?limit=10",
        json!({"comicvine_issue_ids": [ISSUE_ID]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["candidates_total"].as_i64().unwrap() >= 60, "{body}");
    assert_eq!(body["candidates"].as_array().unwrap().len(), 10);
}

#[tokio::test]
async fn compare_cross_account_shared_catalog() {
    let (state, token, csrf, _guard) = setup().await;
    // No credentials.
    let (status, _body) = send(
        &state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/cblSources:compare")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"comicvine_issue_ids": [ISSUE_ID]}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{_body}");
    // A second authenticated account sees the same shared catalog rows:
    // the compare surface reads the shared CBL catalog and is not
    // user-scoped, so cross-account data isolation does not apply.
    let second_token = create_user_token(&state).await;
    let (status, second_body) = post_json(
        &state,
        &second_token,
        &csrf,
        "/api/v2/cblSources:compare",
        json!({"comicvine_issue_ids": [ISSUE_ID]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second_body}");
    let (status, first_body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources:compare",
        json!({"comicvine_issue_ids": [ISSUE_ID]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first_body}");
    assert_eq!(first_body, second_body);
}

/// Create one more catalog user and return a bearer token for it.
async fn create_user_token(state: &Arc<AppState>) -> String {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("cbl-compare-x-{suffix}");
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
        &[&username],
    )
    .await
    .unwrap();
    mint_test_token(&username, &format!("jti-{suffix}"))
}

#[tokio::test]
async fn compare_parity_v1_v2() {
    let (state, token, csrf, _guard) = setup().await;
    let (s1, b1) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl-sources/compare",
        json!({"comicvine_issue_ids": [ISSUE_ID, "4000-999"]}),
    )
    .await;
    let (s2, b2) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources:compare",
        json!({"comicvine_issue_ids": [ISSUE_ID, "4000-999"]}),
    )
    .await;
    assert_eq!(s1, s2);
    assert_eq!(b1, b2);
}

#[tokio::test]
async fn compare_does_not_change_roll_eligibility() {
    let (state, token, csrf, _guard) = setup().await;
    let before = get_eligible(&state, &token, &csrf).await;
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources:compare",
        json!({"comicvine_issue_ids": [ISSUE_ID]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let after = get_eligible(&state, &token, &csrf).await;
    assert_eq!(before, after);
}
