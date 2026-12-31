//! Fixture setup for `thread_tag_filter_queue`, split out so the suite stays
//! under its file-size cap with the #8277 acceptance cases in place.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::Value;
use std::sync::Arc;
use tokio_postgres::Client;
use tower::ServiceExt;

pub(super) fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub(super) struct Ctx {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

pub(super) async fn setup(prefix: &str) -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-tag-filter-secret".into()),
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
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

pub(super) async fn call_as(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    path: &str,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap();
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

pub(super) async fn call(ctx: &Ctx, path: &str) -> (StatusCode, Value) {
    call_as(&ctx.state, &ctx.token, &ctx.csrf, path).await
}

pub(super) async fn thread(conn: &Client, owner: i32, title: &str, queue_position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position,
                              status, created_at, total_issues, reading_progress)
         VALUES ($1, $2, 'Comic', 1, $3, 'active', now(), 1, '0%') RETURNING id",
        &[&owner, &title, &queue_position],
    )
    .await
    .unwrap()
    .get(0)
}

pub(super) async fn issue(
    conn: &Client,
    thread_id: i32,
    number: &str,
    status: &str,
    position: i32,
) -> i32 {
    let id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, $2, $3, $4, now()) RETURNING id",
            &[&thread_id, &number, &status, &position],
        )
        .await
        .unwrap()
        .get(0);
    if status == "unread" {
        conn.execute(
            "UPDATE threads SET next_unread_issue_id = $2, reading_progress = 'in_progress'
             WHERE id = $1",
            &[&thread_id, &id],
        )
        .await
        .unwrap();
    }
    id
}

pub(super) async fn tag(conn: &Client, name: &str, scope: &str, owner: Option<i32>) -> i32 {
    conn.query_one(
        "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
         VALUES ($1, $2, $3, $4, '#DC2626', now(), now()) RETURNING id",
        &[&name.to_lowercase(), &name.to_lowercase(), &scope, &owner],
    )
    .await
    .unwrap()
    .get(0)
}

pub(super) async fn assign_thread(conn: &Client, tag_id: i32, thread_id: i32) {
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, thread_id) VALUES ($1, now(), $2)",
        &[&tag_id, &thread_id],
    )
    .await
    .unwrap();
}

pub(super) async fn assign_issue(conn: &Client, tag_id: i32, issue_id: i32) {
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id) VALUES ($1, now(), $2)",
        &[&tag_id, &issue_id],
    )
    .await
    .unwrap();
}

pub(super) async fn assign_list(conn: &Client, tag_id: i32, list_id: i32) {
    conn.execute(
        "INSERT INTO tag_assignments_arc (tag_id, created_at, custom_cbl_list_id)
         VALUES ($1, now(), $2)",
        &[&tag_id, &list_id],
    )
    .await
    .unwrap();
}

pub(super) async fn reading_list(conn: &Client, owner: i32, name: &str) -> i32 {
    conn.query_one(
        "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
         VALUES ($1, $2, 'loose', now(), now()) RETURNING id",
        &[&owner, &name],
    )
    .await
    .unwrap()
    .get(0)
}

pub(super) async fn entry(conn: &Client, list_id: i32, issue_id: i32, position: i32) {
    conn.execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
         VALUES ($1, $2, $3, now())",
        &[&list_id, &issue_id, &position],
    )
    .await
    .unwrap();
}

pub(super) fn titles(body: &Value) -> Vec<String> {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["title"].as_str().unwrap().to_owned())
        .collect()
}
