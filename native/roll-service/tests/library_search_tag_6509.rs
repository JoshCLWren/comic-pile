#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for #6509: tags inherited through canonical Reading
//! Lists surface in library search; legacy Plan assignments never do.
//! Helpers mirror `library_search_http.rs` (same frozen fixture pattern).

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

/// #6509: tags inherited through a canonical Reading List surface in library
/// search; a legacy Plan assignment alone never does.
#[tokio::test]
async fn reading_list_tag_inherits_in_library_search_6509() {
    let (state, token, owner, _guard) = setup_user("list-tag-search").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, owner, "List Tag Hero", 1).await;
    let member_issue = issue(&conn, thread_id, "1", "unread", 1).await;
    let legacy_only_thread = thread(&conn, owner, "Legacy Only Hero", 2).await;
    let legacy_issue = issue(&conn, legacy_only_thread, "1", "unread", 1).await;

    let tag_id: i32 = conn
        .query_one(
            "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES ('Listy', 'listy', 'private', $1, '#DC2626', now(), now()) RETURNING id",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
             VALUES ($1, 'Listy list', 'loose', now(), now()) RETURNING id",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
         VALUES ($1, $2, 1, now())",
        &[&list_id, &member_issue],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at)
         VALUES ($1, 'ReadingList', $2, now())",
        &[&tag_id, &list_id],
    )
    .await
    .unwrap();
    let plan_id: i32 = conn
        .query_one(
            "INSERT INTO continuity_plans (user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
             VALUES ($1, 'Legacy plan', 'informational', '[]'::json, '[]'::json, now(), now()) RETURNING id",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO reading_plan_issues (plan_id, occurrence_id, issue_id, lane_id, display_position, label)
         VALUES ($1, 'occ-6509-search', $2, 'main', 0, 'Legacy membership')",
        &[&plan_id, &legacy_issue],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at)
         VALUES ($1, 'ContinuityPlan', $2, now())",
        &[&tag_id, &plan_id],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = get(
        &state,
        &token,
        "/api/v2/library/issueMatches?scope=library&q=Hero",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let items = body["items"].as_array().unwrap();
    let member = items
        .iter()
        .find(|item| item["issue_id"].as_i64() == Some(member_issue as i64))
        .expect("member issue in results");
    assert!(
        member["effective_tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tag| tag["id"].as_i64() == Some(tag_id as i64)),
        "canonical list tag must inherit in search: {member:?}"
    );
    let legacy = items
        .iter()
        .find(|item| item["issue_id"].as_i64() == Some(legacy_issue as i64))
        .expect("legacy issue in results");
    assert!(
        !legacy["effective_tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tag| tag["id"].as_i64() == Some(tag_id as i64)),
        "legacy plan tag must not inherit in search: {legacy:?}"
    );
}

#[tokio::test]
async fn historical_plan_batches_are_removal_only_for_the_tag_owner_6509() {
    use test_support::seeded_user::seed_user;
    let state = test_support::test_state(3)
        .await
        .expect("isolated PG fixture");
    let _guard = test_support::reset_for_test(&state).await;
    let (token, csrf, owner) = seed_user(&state, "legacy-owner").await;
    let (other_token, other_csrf, _) = seed_user(&state, "legacy-other").await;
    let conn = state.pool.get().await.unwrap();
    let tag: i32 = conn.query_one(
        "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
         VALUES ('Legacy', 'legacy', 'private', $1, '#DC2626', now(), now()) RETURNING id",
        &[&owner],
    ).await.unwrap().get(0);
    let id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
         VALUES ($1, 'Keep', 'loose', now(), now()) RETURNING id",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    // Same numeric id across target types must not widen the delete.
    conn.execute(
        "INSERT INTO continuity_plans (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
         VALUES ($1, $2, 'Historical', 'informational', '[]', '[]', now(), now())",
        &[&id, &owner],
    ).await.unwrap();
    conn.execute(
        "INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at)
         VALUES ($1, 'ContinuityPlan', $2, now()), ($1, 'ReadingList', $2, now())",
        &[&tag, &id],
    )
    .await
    .unwrap();
    let batch = |token: &str, csrf: &str, kind: &str| {
        router(state.clone()).oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v2/tags/{tag}/{kind}-batches"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .header("x-csrf-token", csrf)
                .body(Body::from(
                    json!({"target_type":"ContinuityPlan","target_ids":[id,id]}).to_string(),
                ))
                .unwrap(),
        )
    };
    assert_eq!(
        batch(&other_token, &other_csrf, "unassignment")
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    let response = batch(&token, &csrf, "unassignment").await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(body["affected_ids"], json!([id]));
    assert_eq!(
        batch(&token, &csrf, "assignment").await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let survivor = conn
        .query_one(
            "SELECT target_type, target_id FROM tag_assignments WHERE tag_id=$1",
            &[&tag],
        )
        .await
        .unwrap();
    assert_eq!(survivor.get::<_, String>(0), "ReadingList");
    assert_eq!(survivor.get::<_, i32>(1), id);
}
