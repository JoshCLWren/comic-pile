#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for `GET /api/v2/creators/showcase` (#6513).
//! Seeds real `integer` rows (issues, threads, events, external identities,
//! mappings) so the library loader's column decoding, SQL scoping and set-based
//! coverage are exercised against the canonical schema. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!(
                        "2001:db8::{:x}",
                        NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)
                    ),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": "correct-horse-battery"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("csrf cookie")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

async fn register_extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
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

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

type Conn = deadpool_postgres::Object;

async fn thread(conn: &Conn, user_id: i32, title: &str, manual: Option<Value>) -> i32 {
    let manual = manual.unwrap_or_else(|| json!([]));
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, \
         manual_creator_credits) VALUES ($1, 0, 1, 'active', $2, $3) RETURNING id",
        &[&title, &user_id, &manual],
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

async fn credit_identity(conn: &Conn, issue_id: i32, external_id: &str, credits: Value) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &json!({"creator_credits": credits})],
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
}

async fn credit_identity_with_cover(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    credits: Value,
    cover_url: &str,
) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[
                &external_id,
                &json!({"creator_credits": credits, "cover_image_url": cover_url}),
            ],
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

fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    authed("GET", path, token, csrf, None)
}

fn writer(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name, "role": "writer"})
}

/// Library: creator 100 writes A#1 (4.5), A#2 (5.0), A#3 (4.0); creator 200
/// writes B#1 (4.5), B#2 (4.5) (tie with 100); creator 300 writes C#1 (unrated).
/// Creator 100 wins the tie-break by key ordering.
async fn seed_showcase(conn: &Conn, user_id: i32) {
    let thread_a = thread(conn, user_id, "Series A", None).await;
    let a1 = issue(conn, thread_a, "1", 1, "read").await;
    let a2 = issue(conn, thread_a, "2", 2, "read").await;
    let a3 = issue(conn, thread_a, "3", 3, "read").await;
    credit_identity(conn, a1, "cv-a1", json!([writer(100, "Writer One")])).await;
    credit_identity(conn, a2, "cv-a2", json!([writer(100, "Writer One")])).await;
    credit_identity(conn, a3, "cv-a3", json!([writer(100, "Writer One")])).await;
    rate(conn, user_id, thread_a, a1, 4.5).await;
    rate(conn, user_id, thread_a, a2, 5.0).await;
    rate(conn, user_id, thread_a, a3, 4.0).await;

    let thread_b = thread(conn, user_id, "Series B", None).await;
    let b1 = issue(conn, thread_b, "1", 1, "read").await;
    let b2 = issue(conn, thread_b, "2", 2, "read").await;
    credit_identity(conn, b1, "cv-b1", json!([writer(200, "Writer Two")])).await;
    credit_identity(conn, b2, "cv-b2", json!([writer(200, "Writer Two")])).await;
    rate(conn, user_id, thread_b, b1, 4.5).await;
    rate(conn, user_id, thread_b, b2, 4.5).await;

    let thread_c = thread(conn, user_id, "Series C", None).await;
    let c1 = issue(conn, thread_c, "1", 1, "read").await;
    credit_identity(conn, c1, "cv-c1", json!([writer(300, "Writer Three")])).await;
    // C#1 is unread/unrated: no rate event.
}

#[tokio::test]
async fn showcase_requires_authentication() {
    let (state, _token, _csrf, _user_id, _guard) = setup_user("showcase-auth").await;
    let (status, _body) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri("/api/v2/creators/showcase")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn showcase_is_bounded_to_4x6_and_deduplicated() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-bound").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase(&conn, user_id).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let scenes = body["scenes"].as_array().expect("scenes array");
    assert!(scenes.len() <= 4, "at most 4 scenes: {scenes:?}");

    let mut total_issues = 0;
    let mut seen_ids: Vec<Value> = Vec::new();
    let mut seen_covers: Vec<Value> = Vec::new();
    for scene in scenes {
        let issues = scene["issues"].as_array().expect("issues array");
        assert!(issues.len() <= 6, "at most 6 issues per scene: {issues:?}");
        total_issues += issues.len();
        for issue in issues {
            seen_ids.push(issue["issue_id"].clone());
            if let Some(cover) = issue["cover_url"].as_str() {
                if !cover.is_empty() {
                    seen_covers.push(json!(cover));
                }
            }
        }
    }
    assert!(
        total_issues <= 24,
        "at most 24 distinct issues: {total_issues}"
    );

    // Issues must be deduplicated.
    let mut id_set: Vec<Value> = Vec::new();
    for id in &seen_ids {
        if !id_set.iter().any(|existing| existing == id) {
            id_set.push(id.clone());
        }
    }
    assert_eq!(
        seen_ids.len(),
        id_set.len(),
        "no duplicate issue ids: {seen_ids:?}"
    );

    // Fallback scene exists.
    let _fallback = body["fallback"].as_object().expect("fallback object");
}

#[tokio::test]
async fn showcase_averages_match_summary_endpoint() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-avg").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase(&conn, user_id).await;

    let (status, showcase) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{showcase:?}");
    let scenes = showcase["scenes"].as_array().expect("scenes array");

    // Top scene should be creator 100 (avg 4.5, tie with 200 but key 100 < 200).
    let top = &scenes[0];
    assert_eq!(top["canonical_creator_key"], "creator:100");
    assert_eq!(top["average_rating"], 4.5);
    assert_eq!(top["ratings_count"], 3);

    // Cross-check against the summaries endpoint.
    let (status, summaries) = send(
        &state,
        get("/api/v2/creators/summaries?keys=creator:100", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    let summary = &summaries["summaries"]["creator:100"];
    assert_eq!(top["average_rating"], summary["average_rating"]);
    assert_eq!(top["ratings_count"], summary["ratings_count"]);
}

#[tokio::test]
async fn showcase_second_reader_library_never_appears() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("showcase-iso-a").await;
    let (token_b, csrf_b, user_b) = register_extra_user(&state, "showcase-iso-b").await;
    let conn = state.pool.get().await.unwrap();
    seed_showcase(&conn, user_a).await;

    // Reader B has no library at all.
    let (status, body_b) = send(&state, get("/api/v2/creators/showcase", &token_b, &csrf_b)).await;
    assert_eq!(status, StatusCode::OK, "{body_b:?}");
    let scenes_b = body_b["scenes"].as_array().expect("scenes array");
    assert_eq!(scenes_b.len(), 0, "B's scenes must be empty: {scenes_b:?}");

    // Reader A sees their own library.
    let (status, body_a) = send(&state, get("/api/v2/creators/showcase", &token_a, &csrf_a)).await;
    assert_eq!(status, StatusCode::OK, "{body_a:?}");
    let scenes_a = body_a["scenes"].as_array().expect("scenes array");
    assert!(!scenes_a.is_empty(), "A's scenes must be non-empty");
    let _ = user_b;
}

#[tokio::test]
async fn showcase_dedupes_cover_urls_across_scenes_and_fallback() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-cover-dedupe").await;
    let conn = state.pool.get().await.unwrap();

    // Scene candidate: creator 100, rated, cover shared.
    let thread_a = thread(&conn, user_id, "Series A", None).await;
    let a1 = issue(&conn, thread_a, "1", 1, "read").await;
    credit_identity_with_cover(
        &conn,
        a1,
        "cv-d1",
        json!([writer(100, "Writer One")]),
        "https://img/shared.jpg",
    )
    .await;
    rate(&conn, user_id, thread_a, a1, 5.0).await;

    // Second scene candidate with the SAME cover URL; its scene becomes empty
    // after cover dedupe and must be dropped.
    let thread_b = thread(&conn, user_id, "Series B", None).await;
    let b1 = issue(&conn, thread_b, "1", 1, "read").await;
    credit_identity_with_cover(
        &conn,
        b1,
        "cv-d2",
        json!([writer(200, "Writer Two")]),
        "https://img/shared.jpg",
    )
    .await;
    rate(&conn, user_id, thread_b, b1, 4.0).await;

    // Fallback candidates (unrated): one repeats scene cover, one unique, one
    // duplicates the unique fallback cover.
    let thread_c = thread(&conn, user_id, "Series C", None).await;
    let c1 = issue(&conn, thread_c, "1", 1, "read").await;
    let c2 = issue(&conn, thread_c, "2", 2, "read").await;
    let c3 = issue(&conn, thread_c, "3", 3, "read").await;
    credit_identity_with_cover(
        &conn,
        c1,
        "cv-d3",
        json!([writer(300, "Writer Three")]),
        "https://img/shared.jpg",
    )
    .await;
    credit_identity_with_cover(
        &conn,
        c2,
        "cv-d4",
        json!([writer(300, "Writer Three")]),
        "https://img/unique.jpg",
    )
    .await;
    credit_identity_with_cover(
        &conn,
        c3,
        "cv-d5",
        json!([writer(300, "Writer Three")]),
        "https://img/unique.jpg",
    )
    .await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let scenes = body["scenes"].as_array().expect("scenes array");
    let fallback = body["fallback"]["issues"]
        .as_array()
        .expect("fallback issues array");

    // No empty scenes survive cover-URL dedupe.
    for scene in scenes {
        let issues = scene["issues"].as_array().expect("issues array");
        assert!(!issues.is_empty(), "scene must not be empty: {scene:?}");
    }

    // Collect every cover URL across scenes + fallback and assert uniqueness.
    let mut seen: Vec<String> = Vec::new();
    for scene in scenes {
        for issue in scene["issues"].as_array().unwrap() {
            if let Some(cover) = issue["cover_url"].as_str() {
                assert!(
                    !seen.iter().any(|existing| existing == cover),
                    "duplicate cover URL across scenes+fallback: {cover} in {body:?}"
                );
                seen.push(cover.to_owned());
            }
        }
    }
    for issue in fallback {
        if let Some(cover) = issue["cover_url"].as_str() {
            assert!(
                !seen.iter().any(|existing| existing == cover),
                "duplicate cover URL across scenes+fallback: {cover} in {body:?}"
            );
            seen.push(cover.to_owned());
        }
    }

    // The unique fallback cover survives; the shared/duplicate ones do not.
    assert!(
        seen.iter().any(|c| c == "https://img/shared.jpg"),
        "shared cover should appear once: {seen:?}"
    );
    assert!(
        seen.iter().any(|c| c == "https://img/unique.jpg"),
        "unique fallback cover should appear once: {seen:?}"
    );
    assert_eq!(
        seen.iter()
            .filter(|c| c.as_str() == "https://img/shared.jpg")
            .count(),
        1,
        "shared cover must appear exactly once: {seen:?}"
    );
    assert_eq!(
        seen.iter()
            .filter(|c| c.as_str() == "https://img/unique.jpg")
            .count(),
        1,
        "unique cover must appear exactly once: {seen:?}"
    );
}

#[tokio::test]
async fn showcase_all_unrated_library_returns_mixed_fallback() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-unrated").await;
    let conn = state.pool.get().await.unwrap();
    let thread = thread(&conn, user_id, "Unrated Series", None).await;
    let i1 = issue(&conn, thread, "1", 1, "read").await;
    let i2 = issue(&conn, thread, "2", 2, "unread").await;
    credit_identity(&conn, i1, "cv-u1", json!([writer(100, "Unrated Writer")])).await;
    credit_identity(&conn, i2, "cv-u2", json!([writer(100, "Unrated Writer")])).await;
    // No rate events: all unrated.

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    // No rated issues -> no ranked scenes.
    assert_eq!(
        scenes.len(),
        0,
        "no ranked scenes for all-unrated: {scenes:?}"
    );

    let fallback = body["fallback"].as_object().expect("fallback object");
    let fallback_issues = fallback["issues"].as_array().expect("fallback issues");
    assert!(
        !fallback_issues.is_empty(),
        "fallback should contain issues"
    );
    // Fallback issues have no rating fields.
    for issue in fallback_issues {
        assert!(
            issue["effective_rating"].is_null(),
            "unrated issue has no rating: {issue:?}"
        );
    }
}

/// Partial coverage: one rated issue lacks creator metadata, so
/// `ratings_complete` is false in the scene coverage.
#[tokio::test]
async fn showcase_reports_partial_coverage() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-partial").await;
    let conn = state.pool.get().await.unwrap();

    // Creator 100 writes one rated issue with metadata (4.0). A second rated
    // issue exists in the library but has no creator metadata at all, so
    // library coverage is partial (ratings_complete = false).
    let thread_a = thread(&conn, user_id, "Partial Series", None).await;
    let a1 = issue(&conn, thread_a, "1", 1, "read").await;
    let a2 = issue(&conn, thread_a, "2", 2, "read").await;
    credit_identity(&conn, a1, "cv-p1", json!([writer(100, "Partial Writer")])).await;
    // a2 has no credit_identity call: no creator metadata.
    rate(&conn, user_id, thread_a, a1, 4.0).await;
    rate(&conn, user_id, thread_a, a2, 5.0).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert!(!scenes.is_empty(), "should have a scene: {scenes:?}");
    let scene = &scenes[0];
    assert_eq!(scene["canonical_creator_key"], "creator:100");
    // Library-wide coverage: 2 rated total, 1 with creator metadata.
    assert_eq!(scene["coverage"]["rated_issues_total"], 2);
    assert_eq!(scene["coverage"]["rated_issues_with_creator_metadata"], 1);
    assert_eq!(scene["coverage"]["ratings_complete"], false);
    // Creator 100's headline average: only a1 has a headline credit + rating.
    assert_eq!(scene["average_rating"], 4.0);
    assert_eq!(scene["ratings_count"], 1);
}

#[tokio::test]
async fn showcase_insufficient_sample_and_ties() {
    let (state, token, csrf, user_id, _guard) = setup_user("showcase-ties").await;
    let conn = state.pool.get().await.unwrap();

    // Creator 100: one rated issue at 5.0 (insufficient sample of 1 < 5).
    let thread_a = thread(&conn, user_id, "Tie Series A", None).await;
    let a1 = issue(&conn, thread_a, "1", 1, "read").await;
    credit_identity(&conn, a1, "cv-ta1", json!([writer(100, "Tie Writer A")])).await;
    rate(&conn, user_id, thread_a, a1, 5.0).await;

    // Creator 200: one rated issue at 5.0 (tie average, but fewer rated issues).
    let thread_b = thread(&conn, user_id, "Tie Series B", None).await;
    let b1 = issue(&conn, thread_b, "1", 1, "read").await;
    credit_identity(&conn, b1, "cv-tb1", json!([writer(200, "Tie Writer B")])).await;
    rate(&conn, user_id, thread_b, b1, 5.0).await;

    let (status, body) = send(&state, get("/api/v2/creators/showcase", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert!(!scenes.is_empty(), "should have at least one scene");
    // Both creators have the same average (5.0), tie broken by creator key (100 < 200).
    let top = &scenes[0];
    assert_eq!(top["canonical_creator_key"], "creator:100");
    assert_eq!(top["average_rating"], 5.0);
    assert_eq!(top["ratings_count"], 1);
}
