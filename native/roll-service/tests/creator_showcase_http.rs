#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for the ambient cover showcase (#6267).
//!
//! Exercises the real mounted router against the disposable canonical schema:
//! reader isolation, canonical creator analytics, rating ranking, cover
//! resolution, deduplication, bounded response size and the unauthenticated
//! error path. Requires `RUST_ROLL_TEST_DATABASE_URL`.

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

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);
const PASSWORD: &str = "correct-horse-battery";
const PATH: &str = "/api/v2/creatorShowcases";

type Conn = deadpool_postgres::Object;

async fn state() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let client = NEXT_CLIENT.fetch_add(1, Ordering::Relaxed);
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header("x-forwarded-for", format!("198.51.100.{client}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": PASSWORD,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|rest| rest.split(';').next())
        .expect("register sets a CSRF cookie")
        .to_string();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_string();
    let id = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get::<_, i32>(0);
    (token, csrf, id)
}

async fn get(state: &Arc<AppState>, token: &str, csrf: &str) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(PATH)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (user_id, title, issues_remaining, status, queue_position, total_issues, reading_progress)
         VALUES ($1, $2, 1, 'active', 1, 1, '0%') RETURNING id",
        &[&user_id, &title],
    )
    .await
    .unwrap()
    .get::<_, i32>(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
         VALUES ($1, $2, 'read', NOW(), $3) RETURNING id",
        &[&thread_id, &number, &position],
    )
    .await
    .unwrap()
    .get::<_, i32>(0)
}

/// Confirmed ComicVine identity carrying both canonical credits and stored art.
async fn identify(conn: &Conn, issue_id: i32, external_id: &str, creator_id: i64, cover: &str) {
    let metadata = json!({
        "primary_image": cover,
        "creator_credits": [{"id": creator_id, "name": "Writer One", "role": "writer"}],
    });
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &metadata],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
         VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
}

async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (user_id, type, timestamp, thread_id, issue_id, rating)
         VALUES ($1, 'rate', NOW(), $2, $3, $4)",
        &[&user_id, &thread_id, &issue_id, &rating],
    )
    .await
    .unwrap();
}

fn unique(prefix: &str) -> String {
    format!(
        "{prefix}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}

#[tokio::test]
async fn showcase_is_owner_scoped_bounded_and_ranked() {
    let (state, _guard) = state().await;
    let (token, csrf, user_id) = register(&state, &unique("showcase-owner")).await;
    let (_other_token, _other_csrf, other_id) = register(&state, &unique("showcase-other")).await;
    let conn = state.pool.get().await.unwrap();

    // Creator 100: seven rated issues across two series, each with stored art;
    // only the six highest-rated covers are illustrated.
    let a = thread(&conn, user_id, "Series A").await;
    let b = thread(&conn, user_id, "Series B").await;
    for index in 0..7 {
        let thread_id = if index < 4 { a } else { b };
        let issue_id = issue(&conn, thread_id, &(index + 1).to_string(), index).await;
        identify(
            &conn,
            issue_id,
            &format!("cv-showcase-{index}"),
            100,
            &format!("https://comicvine.gamespot.com/a/uploads/scale_small/cover-{index}.jpg"),
        )
        .await;
        rate(
            &conn,
            user_id,
            thread_id,
            issue_id,
            4.0 + index as f64 * 0.2,
        )
        .await;
    }
    // Creator 200: a single rated issue, honestly labelled as a small sample.
    let c = thread(&conn, user_id, "Series C").await;
    let c_issue = issue(&conn, c, "1", 0).await;
    identify(
        &conn,
        c_issue,
        "cv-showcase-solo",
        200,
        "https://cdn.test/solo.jpg",
    )
    .await;
    rate(&conn, user_id, c, c_issue, 2.5).await;

    // An unread, unrated issue outside the creator charts still supplies art
    // for the unranked mixed fallback.
    let d = thread(&conn, user_id, "Series D").await;
    let d_issue = issue(&conn, d, "1", 0).await;
    conn.execute(
        "UPDATE issues SET status = 'unread' WHERE id = $1",
        &[&d_issue],
    )
    .await
    .unwrap();
    identify(
        &conn,
        d_issue,
        "cv-showcase-unrated",
        300,
        "https://cdn.test/unrated.jpg",
    )
    .await;

    // An unread issue without provider metadata must not be treated as a
    // complete creator/cover population.
    let missing = thread(&conn, user_id, "Series E").await;
    let missing_issue = issue(&conn, missing, "1", 0).await;
    conn.execute(
        "UPDATE issues SET status = 'unread' WHERE id = $1",
        &[&missing_issue],
    )
    .await
    .unwrap();

    // A second reader's art must never leak into the first reader's scenes.
    let other_thread = thread(&conn, other_id, "Private Series").await;
    let other_issue = issue(&conn, other_thread, "1", 0).await;
    identify(
        &conn,
        other_issue,
        "cv-showcase-private",
        999,
        "https://cdn.test/private.jpg",
    )
    .await;
    rate(&conn, other_id, other_thread, other_issue, 5.0).await;

    let (status, body) = get(&state, &token, &csrf).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let scenes = body["scenes"].as_array().expect("scenes array");
    assert!(scenes.len() <= 4, "bounded scene count: {}", scenes.len());
    let all_issues: Vec<&Value> = scenes
        .iter()
        .flat_map(|scene| scene["issues"].as_array().unwrap().iter())
        .collect();
    assert!(all_issues.len() <= 24, "bounded issue references");
    let urls: Vec<&str> = all_issues
        .iter()
        .filter_map(|issue| issue["cover_image_url"].as_str())
        .collect();
    assert_eq!(
        urls.iter().collect::<std::collections::HashSet<_>>().len(),
        urls.len(),
        "no repeated cover",
    );
    assert!(
        urls.iter().all(|url| !url.contains("private.jpg")),
        "no cross-reader art"
    );

    let creator_scenes: Vec<&Value> = scenes
        .iter()
        .filter(|scene| scene["kind"] == "creator")
        .collect();
    let top = creator_scenes[0];
    assert_eq!(top["creator_key"], "creator:100");
    assert_eq!(top["creator_name"], "Writer One");
    assert_eq!(top["average_rating"], 4.6);
    assert_eq!(top["rated_sample_count"], 7);
    assert_eq!(top["sample_is_partial"], false);
    assert_eq!(
        top["issues"].as_array().unwrap().len(),
        6,
        "illustrated covers stay bounded below the rated population"
    );
    let ratings: Vec<f64> = top["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["rating"].as_f64().unwrap())
        .collect();
    assert_eq!(ratings, vec![5.2, 5.0, 4.8, 4.6, 4.4, 4.2], "highest first");
    assert!(creator_scenes
        .iter()
        .any(|scene| scene["creator_key"] == "creator:200" && scene["sample_is_partial"] == true));

    let collection = scenes
        .iter()
        .find(|scene| scene["kind"] == "collection")
        .expect("unrated issue supplies a mixed collection scene");
    assert!(collection["average_rating"].is_null());
    assert!(collection["issues"]
        .as_array()
        .unwrap()
        .iter()
        .all(|issue| issue["rating"].is_null()));
    assert!(collection["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|issue| issue["issue_id"] == d_issue));
    assert!(
        body["coverage_note"]
            .as_str()
            .is_some_and(|note| note.contains("lack verified creator metadata")),
        "incomplete metadata is disclosed instead of implied exhaustive",
    );
}

#[tokio::test]
async fn empty_library_and_unauthenticated_request_are_quiet() {
    let (state, _guard) = state().await;
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(PATH)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let (token, csrf, _user_id) = register(&state, &unique("showcase-empty")).await;
    let (status, body) = get(&state, &token, &csrf).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["scenes"].as_array().unwrap().len(), 0);
}
