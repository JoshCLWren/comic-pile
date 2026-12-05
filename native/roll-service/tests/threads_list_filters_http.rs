#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regressions for the documented filtered reads on the
//! canonical v2 Thread List (#5971).
//!
//! Every test drives the mounted router against the canonical disposable
//! PostgreSQL schema and hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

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
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-thread-list-filter-secret".into()),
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

async fn call(ctx: &Ctx, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
        .header("x-csrf-token", ctx.csrf.clone())
        .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
        .body(Body::empty())
        .unwrap();
    let response = router(ctx.state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn seed_thread(
    ctx: &Ctx,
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
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, $3, $4, $5, '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&ctx.user_id, &title, &remaining, &queue_position, &status],
        )
        .await
        .unwrap()
        .get(0)
}

async fn seed_issue(ctx: &Ctx, thread_id: i32, number: &str, position: i32) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, $2, 'unread', $3, NOW()) RETURNING id",
            &[&thread_id, &number, &position],
        )
        .await
        .unwrap()
        .get(0)
}

async fn track(ctx: &Ctx, thread_id: i32, numbers: &[&str]) -> Vec<i32> {
    let mut ids = Vec::new();
    for (index, number) in numbers.iter().enumerate() {
        ids.push(seed_issue(ctx, thread_id, number, index as i32 + 1).await);
    }
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET total_issues = $2, issues_remaining = $2,
                    next_unread_issue_id = $3, reading_progress = 'in_progress'
             WHERE id = $1",
            &[&thread_id, &(numbers.len() as i32), &ids.first().copied()],
        )
        .await
        .unwrap();
    ids
}

async fn set_last_activity(ctx: &Ctx, thread_id: i32, days: i32) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET last_activity_at = NOW() - make_interval(days => $2::int)
             WHERE id = $1",
            &[&thread_id, &days],
        )
        .await
        .unwrap();
}

fn ids(body: &Value) -> Vec<i64> {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["id"].as_i64().unwrap())
        .collect()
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
async fn v2_list_dispatches_the_documented_filtered_collections() {
    let ctx = setup("tlfilter").await;
    let active = seed_thread(&ctx, "Active", "active", 1, 1).await;
    track(&ctx, active, &["1"]).await;
    let completed = seed_thread(&ctx, "Done", "completed", 0, 0).await;
    let excluded = seed_thread(&ctx, "Gone", "excluded", 0, 2).await;

    let (status, body) = call(&ctx, "/api/v2/threads").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(ids(&body), vec![active as i64]);
    assert_eq!(body["active_count"], 1);

    let (status, body) = call(&ctx, "/api/v2/threads?collection=completed").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(ids(&body), vec![completed as i64]);
    assert_eq!(body["active_count"], 0);
    assert_eq!(body["filtered_count"], 1);

    // `filter` is the documented parent-contract alias of `collection`.
    let (status, body) = call(&ctx, "/api/v2/threads?filter=excluded").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(ids(&body), vec![excluded as i64]);
    // Excluded rows never own a live Queue ordinal.
    assert_eq!(body["threads"][0]["queue_position"], 0);

    // The excluded collection is the authoritative exclusion state, not a
    // plain non-active filter: completed rows are never mixed in.
    let (status, body) = call(&ctx, "/api/v2/threads?collection=excluded").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert!(!ids(&body).contains(&(completed as i64)), "{body:?}");

    let (status, body) = call(&ctx, "/api/v2/threads?collection=bogus").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    let (status, body) = call(&ctx, "/api/v2/threads?collection=active&filter=completed").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    let (status, body) = call(&ctx, "/api/v2/threads?collection_id=1").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
}

#[tokio::test]
async fn v2_list_order_by_is_the_documented_alias_of_sort() {
    let ctx = setup("tlorder").await;
    let alpha = seed_thread(&ctx, "Alpha", "active", 1, 1).await;
    track(&ctx, alpha, &["1"]).await;
    let bravo = seed_thread(&ctx, "Bravo", "active", 2, 1).await;
    track(&ctx, bravo, &["1"]).await;
    let done_b = seed_thread(&ctx, "Done Bravo", "completed", 0, 0).await;
    let done_a = seed_thread(&ctx, "Done Alpha", "completed", 0, 0).await;

    let (status, by_sort) = call(&ctx, "/api/v2/threads?sort=title").await;
    assert_eq!(status, StatusCode::OK, "{by_sort:?}");
    let (status, by_order) = call(&ctx, "/api/v2/threads?order_by=title").await;
    assert_eq!(status, StatusCode::OK, "{by_order:?}");
    assert_eq!(ids(&by_sort), ids(&by_order));
    assert_eq!(titles(&by_order), vec!["Alpha", "Bravo"]);

    let (status, done) = call(&ctx, "/api/v2/threads?collection=completed&order_by=title").await;
    assert_eq!(status, StatusCode::OK, "{done:?}");
    assert_eq!(
        ids(&done),
        vec![done_a as i64, done_b as i64],
        "order_by must sort the completed collection too"
    );

    let (status, body) = call(&ctx, "/api/v2/threads?sort=title&order_by=created").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    let (status, body) = call(&ctx, "/api/v2/threads?order_by=bogus").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
}

#[tokio::test]
async fn v2_list_stale_uses_canonical_eligibility_and_a_stable_cursor() {
    let ctx = setup("tlstale").await;
    // NULL activity sorts first, then the oldest timestamp.
    let never = seed_thread(&ctx, "Never Read", "active", 1, 2).await;
    let older = seed_thread(&ctx, "Older", "active", 2, 2).await;
    let old = seed_thread(&ctx, "Old", "active", 3, 2).await;
    let fresh = seed_thread(&ctx, "Fresh", "active", 4, 2).await;
    let prerequisite = seed_thread(&ctx, "Prerequisite", "active", 5, 1).await;
    let source = track(&ctx, prerequisite, &["1"]).await;
    let blocked = seed_thread(&ctx, "Blocked", "active", 6, 1).await;
    let target = track(&ctx, blocked, &["1"]).await;
    for (thread, days) in [(older, 90), (old, 40), (fresh, 1), (blocked, 90)] {
        set_last_activity(&ctx, thread, days).await;
    }
    let pool = ctx.state.pool.get().await.unwrap();
    // The prerequisite series is freshly read, so only its dependent is stale.
    pool.execute(
        "UPDATE threads SET last_activity_at = NOW() WHERE id = $1",
        &[&prerequisite],
    )
    .await
    .unwrap();
    pool.execute(
        "INSERT INTO dependencies
            (source_issue_id, target_issue_id, origin, classification, provenance, created_at)
         VALUES ($1, $2, 'reader', 'A', 'Reader-authored through Dependency Builder', NOW())",
        &[&source[0], &target[0]],
    )
    .await
    .unwrap();
    // A stale eligible thread must never be hidden by the stored block flag.
    pool.execute(
        "UPDATE threads SET is_blocked = TRUE WHERE id = $1",
        &[&older],
    )
    .await
    .unwrap();
    drop(pool);

    let (status, body) = call(&ctx, "/api/v2/threads?collection=stale&days=30").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        ids(&body),
        vec![never as i64, older as i64, old as i64],
        "NULL activity first, then oldest; blocked/fresh excluded"
    );
    assert_eq!(body["threads"][0]["is_blocked"], false);
    assert_eq!(body["threads"][1]["is_blocked"], false);
    assert_eq!(body["filtered_count"], 3);

    let (status, body) = call(&ctx, "/api/v2/threads?collection=stale&days=0").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    let (status, body) = call(&ctx, "/api/v2/threads?collection=stale&days=3700").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");

    // Stable keyset pagination: one row at a time reproduces the full order.
    let mut paged = Vec::new();
    let mut token: Option<String> = None;
    loop {
        let path = match &token {
            Some(token) => format!(
                "/api/v2/threads?collection=stale&days=30&page_size=1&page_token={token}"
            ),
            None => "/api/v2/threads?collection=stale&days=30&page_size=1".to_string(),
        };
        let (status, page) = call(&ctx, &path).await;
        assert_eq!(status, StatusCode::OK, "{page:?}");
        paged.extend(ids(&page));
        token = page["next_page_token"].as_str().map(str::to_owned);
        if token.is_none() {
            break;
        }
    }
    assert_eq!(
        paged,
        vec![never as i64, older as i64, old as i64],
        "cursor pages must not duplicate or skip rows"
    );

    // A cursor is bound to the horizon that issued it.
    let (_, first) = call(
        &ctx,
        "/api/v2/threads?collection=stale&days=10&page_size=1",
    )
    .await;
    let token = first["next_page_token"].as_str().unwrap();
    let (status, body) = call(
        &ctx,
        &format!("/api/v2/threads?collection=stale&days=30&page_token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
}

#[tokio::test]
async fn v2_list_search_pagination_and_counts_cover_filtered_collections() {
    let ctx = setup("tlpage").await;
    for title in ["Alpha One", "Alpha Two", "Beta"] {
        seed_thread(&ctx, title, "completed", 0, 0).await;
    }

    let (status, first) = call(
        &ctx,
        "/api/v2/threads?collection=completed&search=alpha&sort=title&page_size=1",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    assert_eq!(first["filtered_count"], 2);
    assert_eq!(first["threads"].as_array().unwrap().len(), 1);
    let token = first["next_page_token"]
        .as_str()
        .expect("second page token")
        .to_owned();

    let (status, second) = call(
        &ctx,
        &format!(
            "/api/v2/threads?collection=completed&search=alpha&sort=title&page_size=1&page_token={token}"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second:?}");
    assert_eq!(second["next_page_token"], Value::Null);
    let mut ordered = titles(&first);
    ordered.extend(titles(&second));
    assert_eq!(ordered, vec!["Alpha One", "Alpha Two"]);

    // The same bounded page contract applies to the excluded collection.
    let (status, body) =
        call(&ctx, "/api/v2/threads?collection=excluded&search=alpha&page_size=50").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["filtered_count"], 0);
    assert!(ids(&body).is_empty());

    let (status, body) = call(&ctx, "/api/v2/threads?collection=completed&search=").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
}
