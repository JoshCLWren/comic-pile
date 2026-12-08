#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for the native `/api/v2/comicvine/issues:import`
//! single-issue import flow (#6336): joining an owned confirmed series thread,
//! the structured `issue_number_conflict` 409, and volume-identity validation.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database) and
//! hard-fails without it. Split out of `comicvine_v2_http.rs`.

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

/// `(state, bearer token, csrf token, user id, reset guard)`.
type Session = (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup_user(prefix: &str) -> Session {
    let url = test_support::database_url().await;
    let app = test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".to_string()),
            _ => None,
        })
        .unwrap(),
    );
    let state = Arc::new(app);
    let guard = test_support::reset_for_test(&state).await;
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

fn set_key(present: bool) {
    if present {
        std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    } else {
        std::env::remove_var("COMICVINE_API_KEY");
    }
}

type Conn = deadpool_postgres::Object;

async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, total_issues, queue_position, \
         status, user_id) VALUES ($1, 1, 1, 1, 'active', $2) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'unread', NOW(), $3) RETURNING id",
        &[&thread_id, &number, &position],
    )
    .await
    .unwrap()
    .get(0)
}

fn call(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

/// When the caller knows the volume identity and it matches an owned confirmed
/// series thread, the issue joins that thread instead of creating a duplicate.
#[tokio::test]
async fn import_issue_joins_existing_series_when_volume_matches() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impjoin").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Astonishing X-Men").await;
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'series', '4050-123', $1, NOW(), NOW()) RETURNING id",
            &[&json!({"volume": {"id": 123, "name": "Astonishing X-Men (1999)"}})],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, \
         confidence, created_at, updated_at) VALUES ($1, $2, 'confirmed', 1.0, NOW(), NOW())",
        &[&t, &series_identity],
    )
    .await
    .unwrap();

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Astonishing X-Men",
                "comicvine_issue_id": 7771,
                "issue_number": "1",
                "comicvine_volume_id": "4050-123",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    // Joined the existing thread, no new thread was created.
    let thread_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(thread_count, 1);
    // The new issue is in the existing thread.
    let issue_count: i64 = conn
        .query_one("SELECT count(*) FROM issues WHERE thread_id = $1", &[&t])
        .await
        .unwrap()
        .get(0);
    assert_eq!(issue_count, 1);
    // The response references the existing thread.
    assert_eq!(body["thread_id"].as_i64().unwrap() as i32, t);
}

/// Joining a series thread inserts the issue in natural order and shifts
/// later positions instead of appending.
#[tokio::test]
async fn import_issue_joins_existing_series_in_natural_issue_order() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-imporder").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Astonishing X-Men").await;
    issue(&conn, t, "2", 1).await;
    issue(&conn, t, "3", 2).await;
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'series', '4050-777', $1, NOW(), NOW()) RETURNING id",
            &[&json!({"volume": {"id": 777, "name": "Astonishing X-Men (1999)"}})],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, \
         confidence, created_at, updated_at) VALUES ($1, $2, 'confirmed', 1.0, NOW(), NOW())",
        &[&t, &series_identity],
    )
    .await
    .unwrap();

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Astonishing X-Men",
                "comicvine_issue_id": 7770,
                "issue_number": "1",
                "comicvine_volume_id": "4050-777",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"].as_i64().unwrap() as i32, t);
    let rows = conn
        .query(
            "SELECT issue_number, position FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&t],
        )
        .await
        .unwrap();
    let positions: Vec<(String, i32)> = rows
        .iter()
        .map(|row| (row.get::<_, String>(0), row.get::<_, i32>(1)))
        .collect();
    assert_eq!(
        positions,
        vec![
            ("1".to_string(), 1),
            ("2".to_string(), 2),
            ("3".to_string(), 3),
        ]
    );
}

/// When the issue number already exists in the target series thread, the
/// import refuses with a structured `issue_number_conflict` 409.
#[tokio::test]
async fn import_issue_issue_number_conflict_in_existing_series() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "X-Men / Dr. Doom '98").await;
    issue(&conn, t, "1", 1).await;
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'series', '26316', $1, NOW(), NOW()) RETURNING id",
            &[&json!({"volume": {"id": 26316, "name": "X-Men / Dr. Doom '98 (1998)"}})],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, \
         confidence, created_at, updated_at) VALUES ($1, $2, 'confirmed', 1.0, NOW(), NOW())",
        &[&t, &series_identity],
    )
    .await
    .unwrap();

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "X-Men / Dr. Doom '98",
                "comicvine_issue_id": 8881,
                "issue_number": "1",
                "comicvine_volume_id": "26316",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(body["detail"]["code"], "issue_number_conflict");
    assert_eq!(body["detail"]["thread_id"].as_i64().unwrap() as i32, t);
    assert_eq!(body["detail"]["issue_number"], "1");
    assert_eq!(
        body["detail"]["message"],
        "Issue #1 already exists in \"X-Men / Dr. Doom '98\""
    );
    // No new thread was created.
    let thread_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(thread_count, 1);
}

/// A bare volume id (without the `4050-` prefix) also matches an owned series.
#[tokio::test]
async fn import_issue_joins_existing_series_with_bare_volume_id() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impbarevol").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "Ultimate Spider-Man").await;
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'series', '40501', $1, NOW(), NOW()) RETURNING id",
            &[&json!({"volume": {"id": 40501, "name": "Ultimate Spider-Man"}})],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, \
         confidence, created_at, updated_at) VALUES ($1, $2, 'confirmed', 1.0, NOW(), NOW())",
        &[&t, &series_identity],
    )
    .await
    .unwrap();

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Ultimate Spider-Man",
                "comicvine_issue_id": 9991,
                "issue_number": "5",
                "comicvine_volume_id": "40501",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"].as_i64().unwrap() as i32, t);
    let issue_count: i64 = conn
        .query_one("SELECT count(*) FROM issues WHERE thread_id = $1", &[&t])
        .await
        .unwrap()
        .get(0);
    assert_eq!(issue_count, 1);
}

/// Invalid volume identity format is rejected as unprocessable.
#[tokio::test]
async fn import_issue_rejects_invalid_volume_identity() {
    let (state, token, csrf, _user, _guard) = setup_user("cvv2-impbadvol").await;
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "X",
                "comicvine_issue_id": 1,
                "comicvine_volume_id": "not-a-number",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(body["detail"], "Validation failed");
}
