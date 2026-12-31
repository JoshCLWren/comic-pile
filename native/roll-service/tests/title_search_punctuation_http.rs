#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8261: My Comics title search (library issue matches and the queue list)
//! ignores case, spacing, hyphens and punctuation on both sides. Split out of
//! `library_search_http.rs` and `threads_lifecycle_http.rs` so neither file
//! grows past the file-size ratchet. Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_postgres::Client;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup(prefix: &str) -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("3".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = test_support::seeded_user::seed_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn second_user(ctx: &Ctx) -> (String, String, i32) {
    test_support::seeded_user::seed_user(
        &ctx.state,
        &format!("other-{}-{}", std::process::id(), unique_suffix()),
    )
    .await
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

async fn call(ctx: &Ctx, path: &str) -> (StatusCode, Value) {
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .header("x-csrf-token", &ctx.csrf)
                .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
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

async fn seed_thread(
    ctx: &Ctx,
    user_id: i32,
    title: &str,
    status: &str,
    queue_position: i32,
    remaining: i32,
) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, $3, $4, $5, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title, &remaining, &queue_position, &status],
        )
        .await
        .unwrap()
        .get(0)
}

/// #8261: library search title matching ignores case, spacing, hyphens and
/// punctuation on both sides, treats the query's wildcard characters as
/// literal, preserves issue-number matching, and stays owner-scoped.
#[tokio::test]
async fn issue_search_matches_titles_punctuation_insensitively() {
    let ctx = setup("libsearch-punct").await;
    let (state, token, owner) = (&ctx.state, &ctx.token, ctx.user_id);
    let conn = state.pool.get().await.unwrap();
    let stranger = stranger(&conn, "libsearch-punct").await;
    let star = thread(&conn, owner, "Star-Lord", 1).await;
    let star_issue = issue(&conn, star, "1", "unread", 1).await;
    let spider = thread(&conn, owner, "Spider-Man", 2).await;
    let spider_issue = issue(&conn, spider, "2", "unread", 1).await;
    let batman = thread(&conn, owner, "Batman", 3).await;
    let batman_issue = issue(&conn, batman, "3", "unread", 1).await;
    let foreign = thread(&conn, stranger, "Star-Lord of Another", 1).await;
    let foreign_issue = issue(&conn, foreign, "9", "unread", 1).await;

    for query in ["starlord", "Star-Lord", "STAR-LORD"] {
        let (status, body) = get(
            state,
            token,
            &format!("/api/v2/library/issueMatches?scope=library&q={query}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        let items = body["items"].as_array().unwrap();
        assert_eq!(
            items
                .iter()
                .map(|item| item["issue_id"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            vec![star_issue as i64],
            "query {query} must find only the Star-Lord series"
        );
    }

    for query in ["spiderman", "Spider-Man"] {
        let (status, body) = get(
            state,
            token,
            &format!("/api/v2/library/issueMatches?scope=library&q={query}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        let items = body["items"].as_array().unwrap();
        assert_eq!(
            items
                .iter()
                .map(|item| item["issue_id"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            vec![spider_issue as i64],
            "query {query} must find only the Spider-Man series"
        );
    }

    // A query with a space must normalize like the hyphenated form.
    let (status, body) = get(
        state,
        token,
        "/api/v2/library/issueMatches?scope=library&q=star%20lord",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(
        items
            .iter()
            .map(|item| item["issue_id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![star_issue as i64],
        "a spaced query must find the Star-Lord series"
    );

    for query in ["nope", "!!!", "-"] {
        let (status, body) = get(
            state,
            token,
            &format!("/api/v2/library/issueMatches?scope=library&q={query}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        assert_eq!(
            body["items"],
            json!([]),
            "query {query} must match nothing"
        );
    }

    // The issue-number match is preserved.
    let (status, body) =
        get(state, token, "/api/v2/library/issueMatches?scope=library&q=3").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(
        items
            .iter()
            .map(|item| item["issue_id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![batman_issue as i64]
    );
    assert!(
        !items
            .iter()
            .any(|item| item["issue_id"].as_i64() == Some(foreign_issue as i64)),
        "another reader's rows must never match: {items:?}"
    );
}

/// #8261: queue search title matching ignores case, spacing, hyphens and
/// punctuation on both sides, treats the query's wildcard characters as
/// literal, and never widens to another reader's rows.
#[tokio::test]
async fn queue_search_matches_titles_punctuation_insensitively() {
    let ctx = setup("lcsearchpunct").await;
    let (_, _, other_id) = second_user(&ctx).await;
    seed_thread(&ctx, other_id, "Star-Lord of Another", "active", 1, 1).await;
    let star = seed_thread(&ctx, ctx.user_id, "Star-Lord", "active", 1, 1).await;
    let spider = seed_thread(&ctx, ctx.user_id, "Spider-Man", "active", 2, 1).await;
    let batman = seed_thread(&ctx, ctx.user_id, "Batman", "active", 3, 1).await;

    for query in ["starlord", "Star-Lord", "STAR-LORD"] {
        let (status, body) = call(&ctx, &format!("/api/v2/threads?search={query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        let ids: Vec<i64> = body["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|thread| thread["id"].as_i64().unwrap())
            .collect();
        assert_eq!(ids, vec![star as i64], "query {query} must find only the Star-Lord series");
        assert!(!ids.contains(&(batman as i64)), "query {query} must not match Batman");
        assert_eq!(body["filtered_count"], 1, "query {query} count");
    }

    for query in ["spiderman", "Spider-Man"] {
        let (status, body) = call(&ctx, &format!("/api/v2/threads?search={query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        let ids: Vec<i64> = body["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|thread| thread["id"].as_i64().unwrap())
            .collect();
        assert_eq!(ids, vec![spider as i64], "query {query} must find only the Spider-Man series");
        assert!(!ids.contains(&(batman as i64)), "query {query} must not match Batman");
    }

    // A query with a space must normalize like the hyphenated form.
    let (status, body) = call(&ctx, "/api/v2/threads?search=star%20lord").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let ids: Vec<i64> = body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![star as i64], "a spaced query must find the Star-Lord series");

    for query in ["nope", "!!!", "-"] {
        let (status, body) = call(&ctx, &format!("/api/v2/threads?search={query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        assert_eq!(body["threads"], json!([]), "query {query} must match nothing");
        assert_eq!(body["filtered_count"], 0, "query {query} count");
    }
}

