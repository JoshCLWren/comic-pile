#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regressions for bulk queue exclusions (#5435).
//!
//! Covers one-action bulk remove/restore for a reading container's series:
//! - bulk exclude creates grouped provenance and removes active threads
//! - excluded threads listing exposes `queue_exclusion_group`
//! - bulk restore and group restore return threads to the active queue
//! - roll eligibility follows queue membership (active count/list)
//!
//! Exercises the mounted router against the canonical disposable PostgreSQL
//! schema and hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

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
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-queue-exclusions-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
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

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 128 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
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

async fn insert_thread(ctx: &Ctx, title: &str, position: i32, status: &str) -> i32 {
    insert_thread_for_user(&ctx.state, ctx.user_id, title, position, status).await
}

async fn insert_thread_for_user(
    state: &Arc<AppState>,
    user_id: i32,
    title: &str,
    position: i32,
    status: &str,
) -> i32 {
    let client = state.pool.get().await.unwrap();
    client
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at) \
             VALUES ($1, $2, 3, $3, $4, NOW()) RETURNING id",
            &[&user_id, &title, &position, &status],
        )
        .await
        .unwrap()
        .get(0)
}

struct ThreadCounters<'a> {
    total_issues: Option<i32>,
    issues_remaining: i32,
    reading_progress: &'a str,
    is_blocked: bool,
}

async fn insert_thread_with_counters(
    state: &Arc<AppState>,
    user_id: i32,
    title: &str,
    position: i32,
    counters: ThreadCounters<'_>,
) -> i32 {
    let client = state.pool.get().await.unwrap();
    client
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, \
                    status, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ($1, $2, $4, $3, 'active', NOW(), $5, $6, $7) RETURNING id",
            &[
                &user_id,
                &title,
                &position,
                &counters.issues_remaining,
                &counters.total_issues,
                &counters.reading_progress,
                &counters.is_blocked,
            ],
        )
        .await
        .unwrap()
        .get(0)
}

async fn insert_issue(state: &Arc<AppState>, thread_id: i32, number: i32, status: &str) -> i32 {
    let client = state.pool.get().await.unwrap();
    let issue_number = number.to_string();
    client
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, $2, $3, $4, NOW()) RETURNING id",
            &[&thread_id, &issue_number, &number, &status],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn bulk_exclude_and_restore_manage_grouped_queue_membership() {
    let ctx = setup("qex").await;
    let t1 = insert_thread(&ctx, "Alpha", 1, "active").await;
    let t2 = insert_thread(&ctx, "Beta", 2, "active").await;
    let t3 = insert_thread(&ctx, "Gamma", 3, "active").await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "thread_ids": [t1, t2],
                "source": { "kind": "reading_list", "id": 42, "name": "My List" }
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let group_id = body["group"]["id"].as_i64().expect("group id") as i32;
    assert_eq!(body["group"]["source_kind"], "reading_list");
    assert_eq!(body["group"]["source_name"], "My List");
    let mut excluded_ids = body["excluded_thread_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect::<Vec<_>>();
    excluded_ids.sort_unstable();
    assert_eq!(excluded_ids, vec![t1, t2]);

    // Excluded listing exposes provenance and groups the removed threads.
    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v1/threads/excluded/threads",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let threads = body["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 2, "{body:?}");
    for thread in threads {
        assert_eq!(
            thread["queue_exclusion_group"]["id"].as_i64().unwrap() as i32,
            group_id
        );
        assert_eq!(
            thread["queue_exclusion_group"]["source_kind"],
            "reading_list"
        );
        assert_eq!(thread["queue_exclusion_group"]["source_name"], "My List");
    }

    // Roll eligibility / active queue membership: only the untouched thread remains.
    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/threads?page_size=50",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(1), "{body:?}");
    let active_ids = body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap() as i32)
        .collect::<Vec<_>>();
    assert_eq!(active_ids, vec![t3], "{body:?}");

    // Restore the whole group in one action.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            &format!("/api/v2/queue-exclusion-groups/{group_id}/restore"),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let mut restored = body["restored_thread_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect::<Vec<_>>();
    restored.sort_unstable();
    assert_eq!(restored, vec![t1, t2]);

    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v1/threads/excluded/threads",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["threads"].as_array().unwrap().len(), 0, "{body:?}");

    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/threads?page_size=50",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(3), "{body:?}");

    // Bulk restore by explicit ids (re-exclude then restore by ids).
    let (status, _body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "thread_ids": [t1, t3],
                "source": { "kind": "reading_plan", "id": 7, "name": "Plan P" }
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [t1, t3] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let mut restored = body["restored_thread_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect::<Vec<_>>();
    restored.sort_unstable();
    assert_eq!(restored, vec![t1, t3]);

    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/threads?page_size=50",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(3), "{body:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn bulk_requests_enforce_thread_id_count_limits() {
    let ctx = setup("qexlim").await;
    let too_many: Vec<i32> = (1..=1001).collect();

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "thread_ids": too_many,
                "source": { "kind": "reading_list", "id": 1, "name": "Big" }
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert!(
        body["detail"].as_str().unwrap_or("").contains("at most"),
        "{body:?}"
    );

    let too_many_restore: Vec<i32> = (1..=1001).collect();
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": too_many_restore })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    assert!(
        body["detail"].as_str().unwrap_or("").contains("at most"),
        "{body:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_bulk_exclude_and_single_exclude_serialize_consistently() {
    let ctx = setup("qexc").await;
    let t1 = insert_thread(&ctx, "A", 1, "active").await;
    let t2 = insert_thread(&ctx, "B", 2, "active").await;
    let t3 = insert_thread(&ctx, "C", 3, "active").await;

    let bulk = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions",
                    &token,
                    &csrf,
                    Some(json!({
                        "thread_ids": [t1, t2],
                        "source": { "kind": "reading_list", "id": 10, "name": "L1" }
                    })),
                ),
            )
            .await
        })
    };
    let single = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions",
                    &token,
                    &csrf,
                    Some(json!({ "thread_ids": [t3] })),
                ),
            )
            .await
        })
    };

    let (r1, r2) = tokio::join!(bulk, single);
    let (s1, b1) = r1.unwrap();
    let (s2, b2) = r2.unwrap();
    assert_eq!(s1, StatusCode::OK, "{b1:?}");
    assert!(s2.is_success(), "{s2:?} {b2:?}");

    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/threads?page_size=50",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(0), "{body:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_group_restore_and_bulk_exclude_do_not_cross_groups() {
    let ctx = setup("qexr").await;
    let t1 = insert_thread(&ctx, "A", 1, "active").await;
    let t2 = insert_thread(&ctx, "B", 2, "active").await;

    // Create initial exclusion group containing both threads.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "thread_ids": [t1, t2],
                "source": { "kind": "reading_list", "id": 1, "name": "Old" }
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let group_id = body["group"]["id"].as_i64().unwrap() as i32;

    // Race: restore old group vs exclude the same threads into a new group.
    let restore = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    &format!("/api/v2/queue-exclusion-groups/{group_id}/restore"),
                    &token,
                    &csrf,
                    None,
                ),
            )
            .await
        })
    };
    let exclude_new = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions",
                    &token,
                    &csrf,
                    Some(json!({
                        "thread_ids": [t1, t2],
                        "source": { "kind": "reading_list", "id": 2, "name": "New" }
                    })),
                ),
            )
            .await
        })
    };

    let (r1, r2) = tokio::join!(restore, exclude_new);
    let (s1, b1) = r1.unwrap();
    let (s2, b2) = r2.unwrap();
    assert_eq!(s1, StatusCode::OK, "{b1:?}");
    assert_eq!(s2, StatusCode::OK, "{b2:?}");

    // Invariant: no thread remains excluded under the old group after a
    // concurrent restore/exclude-new race. Depending on serialization order,
    // threads are either active or excluded under the new group.
    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v1/threads/excluded/threads",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    for thread in body["threads"].as_array().unwrap() {
        let gid = thread["queue_exclusion_group"]["id"].as_i64().unwrap() as i32;
        assert_ne!(
            gid, group_id,
            "thread must not remain in old group: {thread:?}"
        );
        assert_eq!(
            thread["queue_exclusion_group"]["source_name"], "New",
            "excluded threads must belong to the newer group: {thread:?}"
        );
    }

    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/threads?page_size=50",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let active_count = body["active_count"].as_i64().unwrap();
    assert!(active_count == 0 || active_count == 2, "{body:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_bulk_restore_and_single_restore_serialize_consistently() {
    let ctx = setup("qexs").await;
    let t1 = insert_thread(&ctx, "A", 1, "active").await;
    let t2 = insert_thread(&ctx, "B", 2, "active").await;

    let (status, _body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "thread_ids": [t1, t2],
                "source": { "kind": "crossover", "id": 3, "name": "X" }
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let bulk_restore = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions/restore",
                    &token,
                    &csrf,
                    Some(json!({ "thread_ids": [t1, t2] })),
                ),
            )
            .await
        })
    };
    let single_restore = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions/restore",
                    &token,
                    &csrf,
                    Some(json!({ "thread_ids": [t1] })),
                ),
            )
            .await
        })
    };

    let (r1, r2) = tokio::join!(bulk_restore, single_restore);
    let (s1, b1) = r1.unwrap();
    let (s2, b2) = r2.unwrap();
    assert_eq!(s1, StatusCode::OK, "{b1:?}");
    // Single restore may see thread already restored by bulk op.
    assert!(
        s2.is_success() || s2 == StatusCode::CONFLICT || s2 == StatusCode::BAD_REQUEST,
        "{s2:?} {b2:?}"
    );

    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/threads?page_size=50",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(2), "{body:?}");

    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v1/threads/excluded/threads",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["threads"].as_array().unwrap().len(), 0, "{body:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_exclude_persists_without_group_and_is_idempotent() {
    let ctx = setup("qexman").await;
    let excluded = insert_thread(&ctx, "Direct", 1, "active").await;
    let remaining = insert_thread(&ctx, "Still active", 2, "active").await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET is_blocked = true WHERE id = $1",
            &[&excluded],
        )
        .await
        .unwrap();

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [excluded] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["excluded_thread_ids"], json!([excluded]));
    assert!(body["group"].is_null(), "{body:?}");

    let row = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT status, queue_position, queue_position_is_manual, \
                    queue_exclusion_group_id, is_blocked FROM threads WHERE id = $1",
            &[&excluded],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, &str>(0), "excluded");
    assert_eq!(row.get::<_, i32>(1), 0);
    assert!(!row.get::<_, bool>(2));
    assert!(row.get::<_, Option<i32>>(3).is_none());
    assert!(row.get::<_, bool>(4), "exclusion must not clear is_blocked");

    let group_count: i64 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*)::bigint FROM queue_exclusion_groups WHERE user_id = $1",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(group_count, 0);

    // The surviving active thread is renormalized into the vacated position.
    let position: i32 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT queue_position FROM threads WHERE id = $1",
            &[&remaining],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(position, 1);

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [excluded] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["excluded_thread_ids"], json!([]));
    assert!(body["group"].is_null(), "{body:?}");

    let status: String = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT status FROM threads WHERE id = $1", &[&excluded])
        .await
        .unwrap()
        .get(0);
    assert_eq!(status, "excluded");
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_exclude_rejects_missing_and_foreign_ids_without_mutation() {
    let ctx = setup("qex404").await;
    let mine = insert_thread(&ctx, "Mine", 1, "active").await;
    let (_foreign_token, _foreign_csrf, foreign_user) =
        register_user(&ctx.state, &format!("foreign-{}", unique_suffix())).await;
    let foreign = insert_thread_for_user(&ctx.state, foreign_user, "Foreign", 1, "active").await;
    let missing = i32::MAX;

    for ids in [vec![missing], vec![foreign]] {
        let (status, body) = send(
            &ctx.state,
            authed(
                "POST",
                "/api/v2/queue-exclusions",
                &ctx.token,
                &ctx.csrf,
                Some(json!({ "thread_ids": ids })),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    }

    for thread_id in [mine, foreign] {
        let status: String = ctx
            .state
            .pool
            .get()
            .await
            .unwrap()
            .query_one("SELECT status FROM threads WHERE id = $1", &[&thread_id])
            .await
            .unwrap()
            .get(0);
        assert_eq!(status, "active", "thread {thread_id} must be unchanged");
    }

    // Provenance-backed bulk exclusion keeps its tolerant stale-id behavior.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "thread_ids": [missing],
                "source": { "kind": "reading_list", "id": 9, "name": "Stale" }
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["excluded_thread_ids"], json!([]));
    assert!(body["group"].is_null(), "{body:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_exclude_rejects_completed_thread_without_partial_mutation() {
    let ctx = setup("qexbad").await;
    let active = insert_thread(&ctx, "Active", 1, "active").await;
    let completed = insert_thread(&ctx, "Completed", 0, "completed").await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [active, completed] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");

    let rows = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, status, queue_position FROM threads WHERE id = ANY($1::int[]) ORDER BY id",
            &[&vec![active, completed]],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get::<_, i32>(0), active);
    assert_eq!(rows[0].get::<_, &str>(1), "active");
    assert_eq!(rows[0].get::<_, i32>(2), 1);
    assert_eq!(rows[1].get::<_, i32>(0), completed);
    assert_eq!(rows[1].get::<_, &str>(1), "completed");
    assert_eq!(rows[1].get::<_, i32>(2), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn single_id_v2_restore_matches_v1_counters_and_completed_shelf() {
    let ctx = setup("qexrestore").await;
    let counters = || ThreadCounters {
        total_issues: Some(2),
        issues_remaining: 99,
        reading_progress: "in_progress",
        is_blocked: true,
    };
    let active =
        insert_thread_with_counters(&ctx.state, ctx.user_id, "Needs restore", 1, counters()).await;
    let completed =
        insert_thread_with_counters(&ctx.state, ctx.user_id, "Finished shelf", 2, counters()).await;
    // Stays active, so a restore must append after it rather than reuse 1.
    let queued = insert_thread(&ctx, "Queued", 3, "active").await;
    let first_unread = insert_issue(&ctx.state, active, 1, "unread").await;
    insert_issue(&ctx.state, active, 2, "read").await;
    insert_issue(&ctx.state, completed, 1, "read").await;
    insert_issue(&ctx.state, completed, 2, "read").await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [active, completed] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [active] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["restored_thread_ids"], json!([active]));

    let row = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT status, queue_position, total_issues, issues_remaining, \
                    next_unread_issue_id, reading_progress, is_blocked, \
                    queue_position_is_manual, queue_exclusion_group_id \
             FROM threads WHERE id = $1",
            &[&active],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, &str>(0), "active");
    assert_eq!(row.get::<_, i32>(1), 2, "restore appends after the queue");
    assert_eq!(row.get::<_, i32>(2), 2);
    assert_eq!(row.get::<_, i32>(3), 1);
    assert_eq!(row.get::<_, i32>(4), first_unread);
    assert_eq!(row.get::<_, &str>(5), "in_progress");
    assert!(row.get::<_, bool>(6), "partial reads preserve blocking");
    assert!(!row.get::<_, bool>(7));
    assert!(row.get::<_, Option<i32>>(8).is_none());

    let queued_position: i32 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT queue_position FROM threads WHERE id = $1",
            &[&queued],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        queued_position, 1,
        "unrelated active threads keep their slot"
    );

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [completed] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["restored_thread_ids"], json!([completed]));

    let row = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT status, queue_position, total_issues, issues_remaining, \
                    next_unread_issue_id, reading_progress, is_blocked, \
                    queue_position_is_manual, queue_exclusion_group_id \
             FROM threads WHERE id = $1",
            &[&completed],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, &str>(0), "completed");
    assert_eq!(row.get::<_, i32>(1), 0);
    assert_eq!(row.get::<_, i32>(2), 2);
    assert_eq!(row.get::<_, i32>(3), 0);
    assert!(row.get::<_, Option<i32>>(4).is_none());
    assert_eq!(row.get::<_, &str>(5), "completed");
    assert!(!row.get::<_, bool>(6), "completed restore clears blocking");
    assert!(!row.get::<_, bool>(7));
    assert!(row.get::<_, Option<i32>>(8).is_none());

    // Restoring a thread that is no longer excluded is an idempotent no-op.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({ "thread_ids": [completed] })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["restored_thread_ids"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_manual_excludes_serialize_without_groups() {
    let ctx = setup("qexconman").await;
    let t1 = insert_thread(&ctx, "A", 1, "active").await;
    let t2 = insert_thread(&ctx, "B", 2, "active").await;
    let t3 = insert_thread(&ctx, "C", 3, "active").await;

    let first = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions",
                    &token,
                    &csrf,
                    Some(json!({ "thread_ids": [t1, t3] })),
                ),
            )
            .await
        })
    };
    let second = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions",
                    &token,
                    &csrf,
                    Some(json!({ "thread_ids": [t2, t3] })),
                ),
            )
            .await
        })
    };

    let (r1, r2) = tokio::join!(first, second);
    let (s1, b1) = r1.unwrap();
    let (s2, b2) = r2.unwrap();
    assert_eq!(s1, StatusCode::OK, "{b1:?}");
    assert_eq!(s2, StatusCode::OK, "{b2:?}");

    let rows = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT status, queue_position_is_manual, queue_exclusion_group_id \
             FROM threads WHERE id = ANY($1::int[]) ORDER BY id",
            &[&vec![t1, t2, t3]],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    for row in &rows {
        assert_eq!(row.get::<_, &str>(0), "excluded");
        assert!(!row.get::<_, bool>(1));
        assert!(row.get::<_, Option<i32>>(2).is_none());
    }

    let group_count: i64 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*)::bigint FROM queue_exclusion_groups WHERE user_id = $1",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(group_count, 0);
}
