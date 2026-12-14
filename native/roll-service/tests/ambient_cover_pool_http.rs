#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for #6863: bounded reader-owned cover
//! pool. Every request travels through the mounted native router against the
//! canonical disposable schema; no provider socket is opened and no bytes are
//! downloaded. Requires `RUST_ROLL_TEST_DATABASE_URL`.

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
use tokio_postgres::Client;
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

type Session = (
    Arc<AppState>,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

async fn setup_user(prefix: &str) -> Session {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("3".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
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
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_owned();
    let conn = state.pool.get().await.unwrap();
    let owner: i32 = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (state, token, owner, guard)
}

async fn stranger(conn: &Client, prefix: &str) -> i32 {
    conn.query_one(
        "INSERT INTO users (username, email, password_hash) VALUES ($1, $2, 'hash') RETURNING id",
        &[
            &format!("{prefix}-stranger-{}", unique_suffix()),
            &format!("{prefix}-{}@example.com", unique_suffix()),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

async fn thread(conn: &Client, owner: i32, title: &str, queue_position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues, reading_progress)
         VALUES ($1, $2, 'Comic', 3, $3, 'active', now(), 3, '0%') RETURNING id",
        &[&owner, &title, &queue_position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Client, thread_id: i32, number: &str, status: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
         VALUES ($1, $2, $3, now(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn mark_read(conn: &Client, issue_id: i32) {
    conn.execute(
        "UPDATE issues SET status = 'read', read_at = now() WHERE id = $1",
        &[&issue_id],
    )
    .await
    .unwrap();
}

async fn rate_event(conn: &Client, user_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, \"timestamp\", rating, issue_id, user_id)
         VALUES ('rate', now(), $2, $3, $4)",
        &[&rating, &issue_id, &user_id],
    )
    .await
    .unwrap();
}

async fn identity(conn: &Client, external_id: &str, metadata: Value) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES ('comicvine', 'issue', $1, $2, now(), now()) RETURNING id",
        &[&external_id, &metadata],
    )
    .await
    .unwrap()
    .get(0)
}

async fn mapping(conn: &Client, issue_id: i32, identity_id: i32, status: &str) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
             (issue_id, external_identity_id, status, confidence, evidence_json, created_at, updated_at)
          VALUES ($1, $2, $3, 0.9, '{}'::json, now(), now())",
        &[&issue_id, &identity_id, &status],
    )
    .await
    .unwrap();
}

fn cover_metadata(url: &str) -> Value {
    json!({"image": {"original_url": url}})
}

async fn get(state: &Arc<AppState>, token: &str, path: &str) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes).to_string() })),
    )
}

/// All items on every page, walking continuation until exhaustion.
async fn walk_all(state: &Arc<AppState>, token: &str, page: &str) -> Vec<Value> {
    let mut seen = Vec::new();
    let mut page_token: Option<String> = None;
    for _ in 0..100 {
        let mut path = page.to_owned();
        if let Some(ref token_value) = page_token {
            path.push_str(&format!("&page_token={token_value}"));
        }
        let (status, body) = get(state, token, &path).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        let items = body["items"].as_array().unwrap().to_vec();
        for item in &items {
            let id = item["issue_id"].as_i64().unwrap();
            assert!(
                !seen.iter().any(|s| s == id),
                "duplicate issue {id} across pages"
            );
            seen.push(item.clone());
        }
        page_token = body["next_page_token"].as_str().map(str::to_owned);
        if page_token.is_none() {
            break;
        }
    }
    seen
}

#[tokio::test]
async fn cover_pool_returns_distinct_owner_scoped_read_and_rated_covers() {
    let (state, token, owner, _guard) = setup_user("covers").await;
    let conn = state.pool.get().await.unwrap();
    let stranger = stranger(&conn, "covers").await;

    let thread_id = thread(&conn, owner, "Cover Series", 1).await;
    let foreign_thread = thread(&conn, stranger, "Foreign Series", 1).await;

    // Owned, read, usable cover.
    let read_issue = issue(&conn, thread_id, "1", "unread", 1).await;
    mark_read(&conn, read_issue).await;
    let read_id = identity(&conn, "1001", cover_metadata("https://cdn.test/read.jpg")).await;
    mapping(&conn, read_issue, read_id, "confirmed").await;

    // Owned, unread but rated, usable cover.
    let rated_issue = issue(&conn, thread_id, "2", "unread", 2).await;
    let rated_id = identity(&conn, "1002", cover_metadata("https://cdn.test/rated.jpg")).await;
    mapping(&conn, rated_issue, rated_id, "confirmed").await;
    rate_event(&conn, owner, rated_issue, 4.5).await;

    // Owned, read, but no usable cover metadata -> excluded.
    let no_cover = issue(&conn, thread_id, "3", "unread", 3).await;
    mark_read(&conn, no_cover).await;
    let empty_id = identity(&conn, "1003", json!({})).await;
    mapping(&conn, no_cover, empty_id, "confirmed").await;

    // Owned, read, unconfirmed mapping -> excluded.
    let unconfirmed = issue(&conn, thread_id, "4", "unread", 4).await;
    mark_read(&conn, unconfirmed).await;
    let uc_id = identity(&conn, "1004", cover_metadata("https://cdn.test/uc.jpg")).await;
    mapping(&conn, unconfirmed, uc_id, "candidate").await;

    // Foreign reader's read cover -> excluded.
    let foreign_issue = issue(&conn, foreign_thread, "1", "unread", 1).await;
    mark_read(&conn, foreign_issue).await;
    let foreign_id = identity(
        &conn,
        "1005",
        cover_metadata("https://cdn.test/foreign.jpg"),
    )
    .await;
    mapping(&conn, foreign_issue, foreign_id, "confirmed").await;

    // Same issue read and rated -> one reference only.
    let both_issue = issue(&conn, thread_id, "5", "unread", 5).await;
    mark_read(&conn, both_issue).await;
    rate_event(&conn, owner, both_issue, 3.0).await;
    let both_id = identity(&conn, "1006", cover_metadata("https://cdn.test/both.jpg")).await;
    mapping(&conn, both_issue, both_id, "confirmed").await;

    // Undone rating -> excluded.
    let undone_issue = issue(&conn, thread_id, "6", "unread", 6).await;
    conn.execute(
        "INSERT INTO events (type, \"timestamp\", rating, issue_id, user_id, context) VALUES ('rate', now(), 5.0, $1, $2, $3::jsonb)",
        &[&undone_issue, &owner, &"{\"undone_by_snapshot_id\": 7}"],
    )
    .await
    .unwrap();
    let undone_id = identity(&conn, "1007", cover_metadata("https://cdn.test/undone.jpg")).await;
    mapping(&conn, undone_issue, undone_id, "confirmed").await;

    // Merged duplicate -> excluded even though read.
    let merged_issue = issue(&conn, thread_id, "7", "unread", 7).await;
    mark_read(&conn, merged_issue).await;
    conn.execute(
        "UPDATE issues SET merged_into_issue_id = $1 WHERE id = $2",
        &[&read_issue, &merged_issue],
    )
    .await
    .unwrap();
    let merged_id = identity(&conn, "1008", cover_metadata("https://cdn.test/merged.jpg")).await;
    mapping(&conn, merged_issue, merged_id, "confirmed").await;

    let (status, body) = get(&state, &token, "/api/v2/ambient/cover-pool").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 3, "{items:?}"); // read, rated, both
    let ids: Vec<i64> = items
        .iter()
        .map(|i| i["issue_id"].as_i64().unwrap())
        .collect();
    assert!(ids.contains(&(read_issue as i64)));
    assert!(ids.contains(&(rated_issue as i64)));
    assert!(ids.contains(&(both_issue as i64)));
    assert!(!ids.contains(&(no_cover as i64)));
    assert!(!ids.contains(&(unconfirmed as i64)));
    assert!(!ids.contains(&(foreign_issue as i64)));
    assert!(!ids.contains(&(undone_issue as i64)));
    assert!(!ids.contains(&(merged_issue as i64)));
    for item in items {
        assert!(item["image_url"].is_string());
        assert!(!item["image_url"].as_str().unwrap().is_empty());
    }
}

#[tokio::test]
async fn cover_pool_paginates_without_repeats_and_exhausts() {
    let (state, token, owner, _guard) = setup_user("many-covers").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, owner, "Many Covers", 1).await;

    let count: usize = 70; // more than one page at the default limit
    let mut issue_ids = Vec::new();
    for n in 1..=(count as i32) {
        let issue_id = issue(&conn, thread_id, &n.to_string(), "unread", n).await;
        mark_read(&conn, issue_id).await;
        let identity_id = identity(
            &conn,
            &format!("{n}"),
            cover_metadata(&format!("https://cdn.test/{n}.jpg")),
        )
        .await;
        mapping(&conn, issue_id, identity_id, "confirmed").await;
        issue_ids.push(issue_id);
    }

    let seen = walk_all(&state, &token, "/api/v2/ambient/cover-pool?limit=10").await;
    assert_eq!(seen.len(), count, "{:?}", seen.len());
    let seen_ids: Vec<i64> = seen
        .iter()
        .map(|i| i["issue_id"].as_i64().unwrap())
        .collect();
    for id in &issue_ids {
        assert!(seen_ids.contains(&(*id as i64)), "missing issue {id}");
    }
}

#[tokio::test]
async fn cover_pool_deduplicates_repeated_urls_across_issues() {
    let (state, token, owner, _guard) = setup_user("dup-urls").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, owner, "Dup URLs", 1).await;

    // Two distinct issues share one cover URL: only one reference for the URL.
    let a = issue(&conn, thread_id, "1", "unread", 1).await;
    mark_read(&conn, a).await;
    let ia = identity(&conn, "2001", cover_metadata("https://cdn.test/shared.jpg")).await;
    mapping(&conn, a, ia, "confirmed").await;

    let b = issue(&conn, thread_id, "2", "unread", 2).await;
    mark_read(&conn, b).await;
    let ib = identity(&conn, "2002", cover_metadata("https://cdn.test/shared.jpg")).await;
    mapping(&conn, b, ib, "confirmed").await;

    let c = issue(&conn, thread_id, "3", "unread", 3).await;
    mark_read(&conn, c).await;
    let ic = identity(&conn, "2003", cover_metadata("https://cdn.test/unique.jpg")).await;
    mapping(&conn, c, ic, "confirmed").await;

    let (status, body) = get(&state, &token, "/api/v2/ambient/cover-pool").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{items:?}"); // shared URL once + unique
    let urls: Vec<&str> = items
        .iter()
        .map(|i| i["image_url"].as_str().unwrap())
        .collect();
    assert_eq!(
        urls.iter()
            .filter(|u| **u == "https://cdn.test/shared.jpg")
            .count(),
        1
    );
    assert_eq!(
        urls.iter()
            .filter(|u| **u == "https://cdn.test/unique.jpg")
            .count(),
        1
    );
}

#[tokio::test]
async fn cover_pool_owner_isolation_against_second_reader() {
    let (state, token, owner, _guard) = setup_user("isolation").await;
    let conn = state.pool.get().await.unwrap();
    let stranger = stranger(&conn, "isolation").await;

    let thread_id = thread(&conn, owner, "Owner Series", 1).await;
    let foreign_thread = thread(&conn, stranger, "Foreign Series", 1).await;

    let mine = issue(&conn, thread_id, "1", "unread", 1).await;
    mark_read(&conn, mine).await;
    let imine = identity(&conn, "3001", cover_metadata("https://cdn.test/mine.jpg")).await;
    mapping(&conn, mine, imine, "confirmed").await;

    let theirs = issue(&conn, foreign_thread, "1", "unread", 1).await;
    mark_read(&conn, theirs).await;
    let theirs_id = identity(&conn, "3002", cover_metadata("https://cdn.test/theirs.jpg")).await;
    mapping(&conn, theirs, theirs_id, "confirmed").await;

    // Owner's pool contains only the owner's cover.
    let (status, body) = get(&state, &token, "/api/v2/ambient/cover-pool").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["image_url"], "https://cdn.test/mine.jpg");

    // Stranger registers and gets their own pool, not the owner's.
    let (stranger_state, stranger_token, _, _) = setup_user("isolation-stranger").await;
    let (status, body) = get(
        &stranger_state,
        &stranger_token,
        "/api/v2/ambient/cover-pool",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 0);
}

#[tokio::test]
async fn cover_pool_empty_collection_is_valid() {
    let (state, token, _owner, _guard) = setup_user("empty").await;
    let (status, body) = get(&state, &token, "/api/v2/ambient/cover-pool").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["items"].as_array().unwrap().len(), 0);
    assert!(body["next_page_token"].is_null());
}

#[tokio::test]
async fn cover_pool_clamps_limit_and_rejects_bad_cursor() {
    let (state, token, owner, _guard) = setup_user("limits").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, owner, "Limits", 1).await;

    for n in 1..=10 {
        let issue_id = issue(&conn, thread_id, &n.to_string(), "unread", n).await;
        mark_read(&conn, issue_id).await;
        let identity_id = identity(
            &conn,
            &format!("{n}"),
            cover_metadata(&format!("https://cdn.test/{n}.jpg")),
        )
        .await;
        mapping(&conn, issue_id, identity_id, "confirmed").await;
    }

    // Requested more than the max: page is capped at 64 (here only 10 exist).
    let (status, body) = get(&state, &token, "/api/v2/ambient/cover-pool?limit=1000").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["items"].as_array().unwrap().len(), 10);

    // Negative limit clamps to 1.
    let (status, body) = get(&state, &token, "/api/v2/ambient/cover-pool?limit=-5").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["items"].as_array().unwrap().len(), 1);

    // Malformed cursor is rejected before database work.
    let (status, _) = get(
        &state,
        &token,
        "/api/v2/ambient/cover-pool?page_token=not-a-token",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn cover_pool_requires_authentication() {
    let (state, _token, _owner, _guard) = setup_user("auth").await;
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/v2/ambient/cover-pool")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
