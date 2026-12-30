#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed acceptance for #8277: the My Comics queue filters by tags on
//! the server, before pagination, with effective direct/inherited matching.
//!
//! A series-level tag matches its queued series, an unread issue's direct
//! tag (or a Reading List tag inherited by an unread issue) makes the
//! series discoverable, and a tag left only on a read issue does not.
//! Private tags only match for their owner; several tags OR together, the
//! way library search already behaves. Browsing assigns nothing.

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

async fn register(state: &Arc<AppState>, prefix: &str) -> (String, i32) {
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
    (token, owner)
}

async fn setup() -> (
    Arc<AppState>,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone().into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("3".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let (token, owner) = register(&state, "queue-tag").await;
    (state, token, owner, guard)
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

async fn tag(conn: &Client, name: &str, scope: &str, owner: Option<i32>) -> i32 {
    conn.query_one(
        "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
         VALUES ($1, lower($1), $2, $3, '#DC2626', now(), now()) RETURNING id",
        &[&name, &scope, &owner],
    )
    .await
    .unwrap()
    .get(0)
}

async fn assign(
    conn: &Client,
    tag_id: i32,
    issue_id: Option<i32>,
    thread_id: Option<i32>,
    list_id: Option<i32>,
) {
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
         VALUES ($1, now(), $2, $3, $4)",
        &[&tag_id, &issue_id, &thread_id, &list_id],
    )
    .await
    .unwrap();
}

fn titles(body: &Value) -> Vec<&str> {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["title"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn queue_tag_filter_matches_effective_tags_before_pagination_8277() {
    let (state, token, owner, _guard) = setup().await;
    let (_other_token, other) = register(&state, "queue-tag-other").await;
    let conn = state.pool.get().await.unwrap();

    let physical = tag(&conn, "physical", "private", Some(owner)).await;
    let second = tag(&conn, "favorites", "private", Some(owner)).await;
    let global = tag(&conn, "event", "global", None).await;
    let secret = tag(&conn, "secret", "private", Some(other)).await;

    // Series-level private tag.
    let alpha = thread(&conn, owner, "Tag Hero Alpha", 1).await;
    issue(&conn, alpha, "1", "unread", 1).await;
    assign(&conn, physical, None, Some(alpha), None).await;
    // Direct tag on an unread issue.
    let bravo = thread(&conn, owner, "Tag Hero Bravo", 2).await;
    let bravo_issue = issue(&conn, bravo, "1", "unread", 1).await;
    assign(&conn, physical, Some(bravo_issue), None, None).await;
    // Tag only on a read issue: must not surface the series.
    let charlie = thread(&conn, owner, "Tag Hero Charlie", 3).await;
    let charlie_read = issue(&conn, charlie, "1", "read", 1).await;
    issue(&conn, charlie, "2", "unread", 2).await;
    assign(&conn, physical, Some(charlie_read), None, None).await;
    // Reading List tag inherited by an unread issue.
    let delta = thread(&conn, owner, "Tag Hero Delta", 4).await;
    let delta_issue = issue(&conn, delta, "1", "unread", 1).await;
    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
             VALUES ($1, 'Physical list', 'loose', now(), now()) RETURNING id",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
         VALUES ($1, $2, 1, now())",
        &[&list_id, &delta_issue],
    )
    .await
    .unwrap();
    assign(&conn, physical, None, None, Some(list_id)).await;
    // Second private tag, global tag, another reader's private tag, untagged.
    let echo = thread(&conn, owner, "Tag Hero Echo", 5).await;
    issue(&conn, echo, "1", "unread", 1).await;
    assign(&conn, second, None, Some(echo), None).await;
    let foxtrot = thread(&conn, owner, "Tag Hero Foxtrot", 6).await;
    issue(&conn, foxtrot, "1", "unread", 1).await;
    assign(&conn, global, None, Some(foxtrot), None).await;
    let golf = thread(&conn, owner, "Tag Hero Golf", 7).await;
    issue(&conn, golf, "1", "unread", 1).await;
    assign(&conn, secret, None, Some(golf), None).await;
    let hotel = thread(&conn, owner, "Tag Hero Hotel", 8).await;
    issue(&conn, hotel, "1", "unread", 1).await;
    let assignments_before: i64 = conn
        .query_one("SELECT COUNT(*) FROM tag_assignments_arc", &[])
        .await
        .unwrap()
        .get(0);
    drop(conn);

    // Direct + inherited, read-only excluded; global count stays whole-queue.
    let (status, body) = get(&state, &token, &format!("/api/v2/threads?tags={physical}")).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        titles(&body),
        ["Tag Hero Alpha", "Tag Hero Bravo", "Tag Hero Delta"]
    );
    assert_eq!(body["filtered_count"], json!(3));
    assert_eq!(body["active_count"], json!(8));

    // Several tags OR together, combined with search, browse and sort.
    let (status, body) = get(
        &state,
        &token,
        &format!(
            "/api/v2/threads?tags={second},{physical}&search=Tag%20Hero&browse=unmapped&sort=title"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        titles(&body),
        [
            "Tag Hero Alpha",
            "Tag Hero Bravo",
            "Tag Hero Delta",
            "Tag Hero Echo"
        ]
    );
    assert_eq!(body["filtered_count"], json!(4));

    // Global tags match; another reader's private tag never does.
    let (_, body) = get(&state, &token, &format!("/api/v2/threads?tags={global}")).await;
    assert_eq!(titles(&body), ["Tag Hero Foxtrot"]);
    let (_, body) = get(&state, &token, &format!("/api/v2/threads?tags={secret}")).await;
    assert_eq!(titles(&body), Vec::<&str>::new());
    assert_eq!(body["filtered_count"], json!(0));
    assert_eq!(body["active_count"], json!(8));

    // Filtering happens before page boundaries: later matches arrive on
    // later cursor pages and the count describes every match.
    let base = format!("/api/v2/threads?tags={physical},{second},{global}&sort=title&page_size=2");
    let (status, page1) = get(&state, &token, &base).await;
    assert_eq!(status, StatusCode::OK, "{page1:?}");
    assert_eq!(titles(&page1), ["Tag Hero Alpha", "Tag Hero Bravo"]);
    assert_eq!(page1["filtered_count"], json!(5));
    let cursor = page1["next_page_token"].as_str().unwrap().to_owned();
    let (status, page2) = get(&state, &token, &format!("{base}&page_token={cursor}")).await;
    assert_eq!(status, StatusCode::OK, "{page2:?}");
    assert_eq!(titles(&page2), ["Tag Hero Delta", "Tag Hero Echo"]);
    let cursor2 = page2["next_page_token"].as_str().unwrap().to_owned();
    let (_, page3) = get(&state, &token, &format!("{base}&page_token={cursor2}")).await;
    assert_eq!(titles(&page3), ["Tag Hero Foxtrot"]);
    assert!(page3["next_page_token"].is_null());

    // A cursor cannot be replayed against a different tag set.
    let (status, _) = get(
        &state,
        &token,
        &format!("/api/v2/threads?tags={physical}&sort=title&page_size=2&page_token={cursor}"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Malformed ids and non-active shelves reject instead of ignoring tags.
    let (status, _) = get(&state, &token, "/api/v2/threads?tags=abc").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = get(
        &state,
        &token,
        &format!("/api/v2/threads?collection=completed&tags={physical}"),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Browsing assigned nothing and changed no eligibility state.
    let conn = state.pool.get().await.unwrap();
    let assignments_after: i64 = conn
        .query_one("SELECT COUNT(*) FROM tag_assignments_arc", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(assignments_after, assignments_before);
}
