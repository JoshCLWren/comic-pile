#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]
//! Shared disposable-PostgreSQL fixture for Reading List abandonment tests.
//!
//! Synthetic only: no owner data, titles or production identifiers.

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

pub struct Ctx {
    pub state: Arc<AppState>,
    pub token: String,
    pub csrf: String,
    pub user_id: i32,
    pub _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub async fn setup_with_url(prefix: &str, url: String) -> Ctx {
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-reading-abandonment-secret".into()),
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
    let (token, csrf, user_id) = register_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

pub async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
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
        .unwrap_or_else(|| panic!("csrf cookie missing (status {status})"))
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

pub async fn foreign_user(ctx: &Ctx) -> (String, String, i32) {
    register_user(
        &ctx.state,
        &format!("foreign-{}-{}", std::process::id(), unique_suffix()),
    )
    .await
}

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub fn authed(
    method: &str,
    path: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(payload) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

pub async fn insert_thread(
    ctx: &Ctx,
    user_id: i32,
    title: &str,
    status: &str,
    position: i32,
) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at) \
             VALUES ($1, $2, 0, $3, $4, NOW()) RETURNING id",
            &[&user_id, &title, &position, &status],
        )
        .await
        .unwrap()
        .get(0)
}

pub async fn insert_issue(ctx: &Ctx, thread_id: i32, number: i32, status: &str) -> i32 {
    let issue_number = number.to_string();
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, read_at, created_at) \
             VALUES ($1, $2, $3, $4, CASE WHEN $5 THEN NOW() ELSE NULL END, NOW()) RETURNING id",
            &[
                &thread_id,
                &issue_number,
                &number,
                &status,
                &(status == "read"),
            ],
        )
        .await
        .unwrap()
        .get(0)
}

pub async fn insert_list(ctx: &Ctx, user_id: i32, name: &str, mode: &str) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at) \
             VALUES ($1, $2, $3, NOW(), NOW()) RETURNING id",
            &[&user_id, &name, &mode],
        )
        .await
        .unwrap()
        .get(0)
}

pub async fn insert_entry(
    ctx: &Ctx,
    list_id: i32,
    issue_id: i32,
    position: i32,
    skipped: bool,
    gate: &str,
) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at, skipped, gate) \
             VALUES ($1, $2, $3, NOW(), $4, $5) RETURNING id",
            &[&list_id, &issue_id, &position, &skipped, &gate],
        )
        .await
        .unwrap()
        .get(0)
}

pub async fn insert_prerequisite(ctx: &Ctx, source: i32, target: i32) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) \
             VALUES ($1, $2, 'reader', NOW())",
            &[&source, &target],
        )
        .await
        .unwrap();
}

pub async fn scalar_i64(
    ctx: &Ctx,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> i64 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(sql, params)
        .await
        .unwrap()
        .get(0)
}

pub async fn issue_status(ctx: &Ctx, issue_id: i32) -> String {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT status FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap()
        .get(0)
}

pub async fn entry_skipped(ctx: &Ctx, entry_id: i32) -> bool {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT skipped FROM custom_cbl_entries WHERE id = $1",
            &[&entry_id],
        )
        .await
        .unwrap()
        .get(0)
}

pub struct AuthorityFixture {
    pub list_id: i32,
    pub shared_list_id: i32,
    pub authority_thread: i32,
    pub shared_thread: i32,
    pub planetary_thread: i32,
    pub authority_read_issues: Vec<i32>,
    pub planetary_read_issues: Vec<i32>,
    pub shared_issue: i32,
    pub unread_issue_count: i32,
    pub unread_entry_count: i32,
}

/// Seed the synthetic Authority shape: 18 threads, 147 unread issues, 127
/// unread list entries, 20 historical Authority reads and completed Planetary.
pub async fn seed_authority(ctx: &Ctx) -> AuthorityFixture {
    let authority_thread = insert_thread(ctx, ctx.user_id, "The Authority", "active", 1).await;
    let mut associated = Vec::new();
    for index in 0..16 {
        associated.push(
            insert_thread(
                ctx,
                ctx.user_id,
                &format!("Associated {index:02}"),
                "active",
                index + 2,
            )
            .await,
        );
    }
    let planetary_thread = insert_thread(ctx, ctx.user_id, "Planetary", "completed", 0).await;
    let list_id = insert_list(ctx, ctx.user_id, "Authority personal list", "strict").await;
    let shared_list_id = insert_list(ctx, ctx.user_id, "Shared commitment", "loose").await;

    let mut position = 1;
    let mut authority_read_issues = Vec::new();
    for number in 1..=20 {
        authority_read_issues.push(insert_issue(ctx, authority_thread, number, "read").await);
    }
    let mut unread_entry_count = 0;
    for number in 21..=27 {
        let issue = insert_issue(ctx, authority_thread, number, "unread").await;
        insert_entry(ctx, list_id, issue, position, false, "none").await;
        position += 1;
        unread_entry_count += 1;
    }

    let mut associated_unread: Vec<Vec<i32>> = Vec::new();
    for (index, thread) in associated.iter().enumerate() {
        let count = if index < 12 { 9 } else { 8 };
        let mut issues = Vec::new();
        for offset in 0..count {
            issues.push(insert_issue(ctx, *thread, offset + 1, "unread").await);
        }
        associated_unread.push(issues);
    }
    // 120 of the 140 associated unread issues are list entries; 20 stay
    // outside the list to exercise whole-series expansion. Every series keeps
    // at least one entry, and the shared series keeps all of its issues.
    let shared_issue = associated_unread[0][0];
    for (index, issues) in associated_unread.iter().enumerate() {
        let take = if index == 0 {
            9
        } else if index < 7 {
            8
        } else {
            7
        };
        for issue in issues.iter().take(take) {
            insert_entry(ctx, list_id, *issue, position, false, "none").await;
            position += 1;
            unread_entry_count += 1;
        }
    }
    let planetary_read_issues = vec![
        insert_issue(ctx, planetary_thread, 1, "read").await,
        insert_issue(ctx, planetary_thread, 2, "read").await,
        insert_issue(ctx, planetary_thread, 3, "read").await,
    ];
    for issue in &planetary_read_issues {
        insert_entry(ctx, list_id, *issue, position, false, "none").await;
        position += 1;
    }
    insert_entry(ctx, shared_list_id, shared_issue, 1, false, "none").await;

    AuthorityFixture {
        list_id,
        shared_list_id,
        authority_thread,
        shared_thread: associated[0],
        planetary_thread,
        authority_read_issues,
        planetary_read_issues,
        shared_issue,
        unread_issue_count: 147,
        unread_entry_count,
    }
}

pub struct SmallFixture {
    pub list_id: i32,
    pub thread_a: i32,
    pub thread_b: i32,
    pub issue_a: i32,
    pub issue_b: i32,
    pub entry_a: i32,
    pub entry_b: i32,
}

/// Minimal two-series strict list for focused contract/concurrency tests.
pub async fn seed_small(ctx: &Ctx) -> SmallFixture {
    let thread_a = insert_thread(ctx, ctx.user_id, "Small A", "active", 1).await;
    let thread_b = insert_thread(ctx, ctx.user_id, "Small B", "active", 2).await;
    let list_id = insert_list(ctx, ctx.user_id, "Small list", "strict").await;
    let issue_a = insert_issue(ctx, thread_a, 1, "unread").await;
    let issue_b = insert_issue(ctx, thread_b, 1, "unread").await;
    let entry_a = insert_entry(ctx, list_id, issue_a, 1, false, "none").await;
    let entry_b = insert_entry(ctx, list_id, issue_b, 2, false, "none").await;
    SmallFixture {
        list_id,
        thread_a,
        thread_b,
        issue_a,
        issue_b,
        entry_a,
        entry_b,
    }
}

/// Full ordered source-list participation: id, issue, position, gate, skipped.
pub async fn source_entry_rows(ctx: &Ctx, list_id: i32) -> Vec<(i32, i32, i32, String, bool)> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, issue_id, position, gate, skipped FROM custom_cbl_entries \
             WHERE list_id = $1 ORDER BY position, id",
            &[&list_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4)))
        .collect()
}

/// Exact reading history for the given issues: id, status, read timestamp.
pub async fn issue_history_rows(
    ctx: &Ctx,
    issue_ids: &[i32],
) -> Vec<(i32, String, Option<String>)> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, status, read_at::text FROM issues \
             WHERE id = ANY($1::int[]) ORDER BY id",
            &[&issue_ids],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect()
}

/// Exact reader events: type, rating, thread, issue, owner.
pub async fn event_rows(ctx: &Ctx) -> Vec<(String, Option<f64>, Option<i32>, Option<i32>, i32)> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT type, rating, thread_id, issue_id, user_id FROM events \
             WHERE user_id = $1 ORDER BY id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4)))
        .collect()
}
