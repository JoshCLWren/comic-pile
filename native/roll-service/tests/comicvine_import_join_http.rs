#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for issue #6417: `POST /api/v2/comicvine/issues:import`
//! joins an existing owned series thread when exactly one thread is confirmed to
//! the request's ComicVine volume, and records that mapping for new threads.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

type Conn = deadpool_postgres::Object;
type Session = (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup_user(prefix: &str) -> Session {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    std::env::remove_var("COMICVINE_API_KEY");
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

fn import_call(token: &str, csrf: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/v2/comicvine/issues:import")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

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

async fn seed_series_mapping(conn: &Conn, thread_id: i32, volume_id: i32) -> i32 {
    let external_volume_id = volume_id.to_string();
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, $2, '{}'::json, now(), now()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET external_url = EXCLUDED.external_url \
             RETURNING id",
            &[
                &external_volume_id,
                &format!("https://comicvine.gamespot.com/volume/4050-{volume_id}/"),
            ],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 1.0, now(), now())",
        &[&thread_id, &series_identity],
    )
    .await
    .unwrap();
    series_identity
}

#[tokio::test]
async fn import_issue_joins_existing_series_thread_in_natural_order() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvi-join").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "The Series").await;
    issue(&conn, thread_id, "1", 1).await;
    issue(&conn, thread_id, "3", 2).await;
    seed_series_mapping(&conn, thread_id, 4242).await;

    // The provider URL form `4050-<id>` normalizes to the bare series id.
    let (status, body) = send(
        &state,
        import_call(
            &token,
            &csrf,
            json!({
                "title": "Issue 2", "comicvine_issue_id": 1002, "issue_number": "2",
                "comicvine_volume_id": "4050-4242"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], thread_id);
    let issue_id = body["issue_id"].as_i64().unwrap() as i32;

    let numbers: Vec<String> = conn
        .query(
            "SELECT issue_number FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(numbers, vec!["1", "2", "3"]);
    let imported_number: String = conn
        .query_one(
            "SELECT issue_number FROM issues WHERE id = $1",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(imported_number, "2");

    let counters = conn
        .query_one(
            "SELECT total_issues, issues_remaining, next_unread_issue_id \
             FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap();
    assert_eq!(counters.get::<_, Option<i32>>(0), Some(3));
    assert_eq!(counters.get::<_, Option<i32>>(1), Some(3));
    assert!(counters.get::<_, Option<i32>>(2).is_some());
}

#[tokio::test]
async fn joined_thread_keeps_one_reading_order_membership_for_bare_volume_id() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvi-join-ro").await;
    let conn = state.pool.get().await.unwrap();
    let order: i32 = conn
        .query_one(
            "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'Arc') RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id = thread(&conn, user_id, "The Series").await;
    issue(&conn, thread_id, "1", 1).await;
    seed_series_mapping(&conn, thread_id, 4242).await;
    conn.execute(
        "INSERT INTO reading_order_items (reading_order_id, thread_id, position) VALUES ($1, $2, 1)",
        &[&order, &thread_id],
    )
    .await
    .unwrap();

    let (status, body) = send(
        &state,
        import_call(
            &token,
            &csrf,
            json!({
                "title": "Issue 2", "comicvine_issue_id": 1002, "issue_number": "2",
                "comicvine_volume_id": 4242, "reading_order_id": order
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], thread_id);
    assert_eq!(body["reading_order_id"], order);
    assert_eq!(body["position"], 1);
    let memberships: i64 = conn
        .query_one(
            "SELECT count(*) FROM reading_order_items \
             WHERE reading_order_id = $1 AND thread_id = $2",
            &[&order, &thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(memberships, 1);
}

#[tokio::test]
async fn joined_thread_occupied_number_returns_structured_conflict_and_writes_nothing() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvi-conflict").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "The Series").await;
    let existing_issue = issue(&conn, thread_id, "2", 1).await;
    seed_series_mapping(&conn, thread_id, 4242).await;

    let (status, body) = send(
        &state,
        import_call(
            &token,
            &csrf,
            json!({
                "title": "Another Issue 2", "comicvine_issue_id": 1003, "issue_number": "2",
                "comicvine_volume_id": "4050-4242"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(body["detail"]["code"], "issue_number_conflict");
    assert_eq!(body["detail"]["thread_id"], thread_id);
    assert_eq!(body["detail"]["thread_title"], "The Series");
    assert_eq!(body["detail"]["issue_number"], "2");
    assert_eq!(body["detail"]["existing_issue_id"], existing_issue);
    let issue_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issue_count, 1);
    let identity_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '1003'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(identity_count, 0);
}

#[tokio::test]
async fn new_thread_records_mapping_so_the_next_issue_joins() {
    let (state, token, csrf, _user_id, _guard) = setup_user("cvi-new-map").await;
    let (status, first) = send(
        &state,
        import_call(
            &token,
            &csrf,
            json!({
                "title": "New Series", "comicvine_issue_id": 1001, "issue_number": "1",
                "comicvine_volume_id": 9999
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first:?}");
    let thread_id = first["thread_id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();
    let mapping_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM thread_external_series_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.thread_id = $1 AND m.status = 'confirmed' AND e.external_id = '9999'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count, 1);

    let (status, second) = send(
        &state,
        import_call(
            &token,
            &csrf,
            json!({
                "title": "New Series", "comicvine_issue_id": 1002, "issue_number": "2",
                "comicvine_volume_id": "4050-9999"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{second:?}");
    assert_eq!(second["thread_id"], thread_id);
}

#[tokio::test]
async fn multiple_matching_threads_keep_the_new_thread_import() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvi-multi").await;
    let conn = state.pool.get().await.unwrap();
    let thread1 = thread(&conn, user_id, "Series 1").await;
    let thread2 = thread(&conn, user_id, "Series 2").await;
    seed_series_mapping(&conn, thread1, 4242).await;
    seed_series_mapping(&conn, thread2, 4242).await;

    let (status, body) = send(
        &state,
        import_call(
            &token,
            &csrf,
            json!({
                "title": "New Series", "comicvine_issue_id": 1001, "issue_number": "1",
                "comicvine_volume_id": 4242
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let new_thread = body["thread_id"].as_i64().unwrap() as i32;
    assert_ne!(new_thread, thread1);
    assert_ne!(new_thread, thread2);
    let mapping_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM thread_external_series_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.thread_id = $1 AND m.status = 'confirmed' AND e.external_id = '4242'",
            &[&new_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count, 1);
}
