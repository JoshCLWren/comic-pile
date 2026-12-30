#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regressions for the same-path native Thread lifecycle
//! routes (#4832 part A).
//!
//! Every test drives the mounted router against the canonical disposable
//! PostgreSQL schema and hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.
//! The frozen Python handlers (`app/api/thread.py`,
//! `app/services/thread_service.py`) are the behavioral oracle.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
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
    setup_with_pool(prefix, "2").await
}

/// Same fixture as `setup`, with a larger pool for deterministic multi-writer
/// lock tests (a lock holder plus two in-flight requests need three sockets).
async fn setup_with_pool(prefix: &str, pool_size: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-thread-lifecycle-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_owned()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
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
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
}

async fn second_user(ctx: &Ctx) -> (String, String, i32) {
    register_user(
        &ctx.state,
        &format!("other-{}-{}", std::process::id(), unique_suffix()),
    )
    .await
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Same as `send`, but keeps the response headers so the AIP-133 `Location`
/// contract of `POST /api/v2/threads` can be asserted (#5702).
async fn send_with_headers(
    state: &Arc<AppState>,
    request: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        headers,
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
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn call(ctx: &Ctx, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    send(
        &ctx.state,
        authed(method, path, &ctx.token, &ctx.csrf, body),
    )
    .await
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

async fn seed_issue(ctx: &Ctx, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1, $2, $3, $4, NOW()) RETURNING id",
            &[&thread_id, &number, &status, &position],
        )
        .await
        .unwrap()
        .get(0)
}

/// Make a seeded thread an issue-tracked thread with `unread` issues.
async fn track(ctx: &Ctx, thread_id: i32, statuses: &[&str]) -> Vec<i32> {
    let mut ids = Vec::new();
    for (index, status) in statuses.iter().enumerate() {
        ids.push(
            seed_issue(
                ctx,
                thread_id,
                &(index + 1).to_string(),
                index as i32 + 1,
                status,
            )
            .await,
        );
    }
    let unread: Vec<i32> = statuses
        .iter()
        .zip(&ids)
        .filter(|(status, _)| **status == "unread")
        .map(|(_, id)| *id)
        .collect();
    let total = statuses.len() as i32;
    let remaining = unread.len() as i32;
    let next = unread.first().copied();
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET total_issues = $2, issues_remaining = $3,
                    next_unread_issue_id = $4, reading_progress = 'in_progress'
             WHERE id = $1",
            &[&thread_id, &total, &remaining, &next],
        )
        .await
        .unwrap();
    ids
}

async fn thread_row(ctx: &Ctx, thread_id: i32) -> Option<(String, i32, bool)> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_opt(
            "SELECT status, queue_position, queue_position_is_manual FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
}

async fn active_positions(ctx: &Ctx, user_id: i32) -> Vec<(i32, i32)> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, queue_position FROM threads
             WHERE user_id = $1 AND status = 'active' AND queue_position >= 1
             ORDER BY queue_position, id",
            &[&user_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
}

fn keys(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

// ---------------------------------------------------------------------------
// auth / CSRF
// ---------------------------------------------------------------------------

#[tokio::test]
async fn every_lifecycle_route_requires_auth() {
    let ctx = setup("lcauth").await;
    let routes = [
        // #5934: the retired v1 exclude/restore/reactivate writers are covered
        // by their JSON 404 regression below. Every retained write must hit the
        // auth extractor (401), never the inner router's JSON 404 fallback.
        ("POST", "/api/v2/threads"),
        ("POST", "/api/v2/threads:checkDuplicates"),
        ("POST", "/api/v2/reading-order-groups:resolveMemberships"),
        ("PATCH", "/api/v2/threads/1"),
        ("GET", "/api/v2/threads/1/creatorCredits"),
    ];
    for (method, path) in routes {
        let (status, body) = send(
            &ctx.state,
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {path}: {body:?}"
        );
    }
}

#[tokio::test]
async fn mutations_require_a_csrf_token() {
    // csrf_middleware skips all checks when TEST_ENVIRONMENT=true, so pin the
    // process-global flag off for this assertion.
    let _env_guard = TEST_ENV_LOCK.lock().await;
    let _restore = EnvRestore(std::env::var_os("TEST_ENVIRONMENT"));
    std::env::remove_var("TEST_ENVIRONMENT");
    let ctx = setup("lccsrf").await;
    let thread = seed_thread(&ctx, ctx.user_id, "Csrf", "active", 1, 3).await;
    let (status, body) = send(
        &ctx.state,
        Request::builder()
            .method("PATCH")
            .uri(format!("/api/v2/threads/{thread}"))
            .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"title":"No token"}"#))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    assert!(thread_row(&ctx, thread).await.is_some());
}

// ---------------------------------------------------------------------------
// create
// ---------------------------------------------------------------------------

#[tokio::test]
async fn create_returns_201_in_python_field_order_at_queue_end() {
    let ctx = setup("lccreate").await;
    let first = seed_thread(&ctx, ctx.user_id, "Existing", "active", 1, 2).await;
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({
            "title": "Saga",
            "issues_remaining": 4,
            "notes": "  keep ",
            "manual_creator_credits": [
                {"name": "  Brian   K. Vaughan ", "roles": ["Writer", "Writer"], "extra": 1},
                {"name": " "}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(
        keys(&body),
        vec![
            "blocking_reasons",
            "created_at",
            "id",
            "is_blocked",
            "is_test",
            "issues_remaining",
            "last_activity_at",
            "last_rating",
            "manual_creator_credits",
            "next_unread_issue_id",
            "next_unread_issue_number",
            "notes",
            "publishing_run_complete",
            "queue_position",
            "reading_progress",
            "status",
            "title",
            "total_issues"
        ]
    );
    assert_eq!(body["publishing_run_complete"], false, "unknown by default");
    assert!(
        body.get("format").is_none(),
        "retired format must not be serialized"
    );
    assert_eq!(body["status"], "active");
    assert_eq!(body["queue_position"], 2);
    assert_eq!(body["issues_remaining"], 4);
    assert_eq!(body["notes"], "  keep ");
    assert_eq!(body["is_blocked"], false);
    assert_eq!(body["last_rating"], Value::Null);
    assert_eq!(
        body["manual_creator_credits"],
        json!([{"name": "Brian K. Vaughan", "roles": ["Writer"]}])
    );
    assert!(body["created_at"].as_str().unwrap().ends_with('Z'));
    let id = body["id"].as_i64().unwrap() as i32;
    assert_ne!(id, first);
    let (stored_status, position, manual) = thread_row(&ctx, id).await.unwrap();
    assert_eq!(
        (stored_status.as_str(), position, manual),
        ("active", 2, false)
    );
}

#[tokio::test]
async fn create_merges_duplicate_submit_without_retired_format() {
    let ctx = setup("lcdupe").await;
    let payload = json!({"title": "Double Click", "issues_remaining": 3});
    let (first_status, first) = call(&ctx, "POST", "/api/v2/threads", Some(payload.clone())).await;
    let (second_status, second) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({"title": "double click", "issues_remaining": 3})),
    )
    .await;
    assert_eq!(first_status, StatusCode::CREATED);
    assert_eq!(second_status, StatusCode::CREATED);
    assert_eq!(first["id"], second["id"]);
    let count: i64 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);
}

#[tokio::test]
async fn create_with_total_issues_reports_the_unread_issue_count() {
    let ctx = setup("lctracked").await;
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({"title": "Tracked", "issues_remaining": 5,
                    "total_issues": 5, "is_test": true})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    // No issue rows exist yet, so the tracked unread count is zero (Python parity).
    assert_eq!(body["issues_remaining"], 0);
    assert_eq!(body["total_issues"], 5);
    assert_eq!(body["is_test"], true);
}

#[tokio::test]
async fn create_validation_matches_the_fastapi_422_envelope() {
    let ctx = setup("lcvalid").await;
    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(
            json!({"title": "   ", "issues_remaining": -1, "total_issues": 0,
                    "is_test": "perhaps", "manual_creator_credits": ["x"]}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(body["detail"], "Validation failed");
    let errors = body["errors"].as_array().unwrap();
    let fields: Vec<(&str, &str, &str)> = errors
        .iter()
        .map(|error| {
            (
                error["field"].as_str().unwrap(),
                error["type"].as_str().unwrap(),
                error["message"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        fields,
        vec![
            (
                "body.title",
                "value_error",
                "Value error, Title cannot be empty or whitespace only"
            ),
            (
                "body.issues_remaining",
                "greater_than_equal",
                "Input should be greater than or equal to 0"
            ),
            (
                "body.total_issues",
                "greater_than_equal",
                "Input should be greater than or equal to 1"
            ),
            (
                "body.manual_creator_credits.0",
                "dict_type",
                "Input should be a valid dictionary"
            ),
            (
                "body.is_test",
                "bool_parsing",
                "Input should be a valid boolean, unable to interpret input"
            ),
        ]
    );
    assert_eq!(body["body"]["title"], "   ");

    let (missing_status, missing) = call(&ctx, "POST", "/api/v2/threads", None).await;
    assert_eq!(missing_status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(missing["errors"][0]["field"], "body");
    assert_eq!(missing["errors"][0]["type"], "missing");

    let count: i64 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT count(*) FROM threads", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 0, "rejected requests must not write");
}

#[tokio::test]
async fn create_rejects_null_and_non_object_creator_credits() {
    let ctx = setup("lccreatecredits").await;

    // Test explicit null for manual_creator_credits - should give list_type error
    let (status1, body1) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({
            "title": "Test Series",
            "issues_remaining": 1,
            "manual_creator_credits": null
        })),
    )
    .await;
    assert_eq!(status1, StatusCode::UNPROCESSABLE_ENTITY, "{body1:?}");
    assert_eq!(body1["errors"][0]["field"], "body.manual_creator_credits");
    assert_eq!(body1["errors"][0]["type"], "list_type");

    // Test non-object array item - should give dict_type error
    let (status2, body2) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({
            "title": "Test Series 2",
            "issues_remaining": 1,
            "manual_creator_credits": [42]
        })),
    )
    .await;
    assert_eq!(status2, StatusCode::UNPROCESSABLE_ENTITY, "{body2:?}");
    assert_eq!(body2["errors"][0]["field"], "body.manual_creator_credits.0");
    assert_eq!(body2["errors"][0]["type"], "dict_type");

    // Test omitted credits - should succeed with empty array
    let (status3, body3) = call(
        &ctx,
        "POST",
        "/api/v2/threads",
        Some(json!({
            "title": "Test Series 3",
            "issues_remaining": 1
        })),
    )
    .await;
    assert_eq!(status3, StatusCode::CREATED, "{body3:?}");
    assert_eq!(body3["manual_creator_credits"], json!([]));
}

// ---------------------------------------------------------------------------
// POST /api/v2/threads — AIP-133 standard Create (#5702)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn create_v2_returns_201_with_location_and_owner_scoped_thread() {
    let ctx = setup("lcv2create").await;
    let (status, headers, body) = send_with_headers(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/threads",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "title": "V2 Saga",
                    "issues_remaining": 4,
                "notes": "  keep "
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert!(
        body.get("format").is_none(),
        "retired format must not be serialized"
    );
    assert_eq!(body["status"], "active");
    assert_eq!(body["queue_position"], 1);
    assert_eq!(body["notes"], "  keep ");
    let id = body["id"].as_i64().unwrap() as i32;
    assert_eq!(
        headers
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok()),
        Some(format!("/api/v2/threads/{id}").as_str()),
        "AIP-133 Create must name the created collection member"
    );

    let conn = ctx.state.pool.get().await.unwrap();
    let row = conn
        .query_one(
            "SELECT user_id, queue_position FROM threads WHERE id = $1",
            &[&id],
        )
        .await
        .unwrap();
    let owner: i32 = row.get(0);
    let position: i32 = row.get(1);
    assert_eq!(owner, ctx.user_id, "owner must be the authenticated reader");
    assert_eq!(position, 1);
    let side_effects: i64 = conn
        .query_one(
            "SELECT (SELECT count(*) FROM issues WHERE thread_id = $1)
                  + (SELECT count(*) FROM dependencies)",
            &[&id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        side_effects, 0,
        "v2 create must not create issues or dependencies"
    );
}

#[tokio::test]
async fn create_v2_keeps_duplicate_merge_and_validation_contract() {
    let ctx = setup("lcv2dupe").await;
    let payload = json!({"title": "V2 Double Click", "issues_remaining": 3});
    let (first_status, _, first) = send_with_headers(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/threads",
            &ctx.token,
            &ctx.csrf,
            Some(payload.clone()),
        ),
    )
    .await;
    let (second_status, _, second) = send_with_headers(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/threads",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"title": "v2 double click", "issues_remaining": 3})),
        ),
    )
    .await;
    assert_eq!(first_status, StatusCode::CREATED);
    assert_eq!(second_status, StatusCode::CREATED);
    assert_eq!(first["id"], second["id"], "double-submit must still merge");

    let (invalid_status, _, invalid) = send_with_headers(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/threads",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"title": "   ", "issues_remaining": -1})),
        ),
    )
    .await;
    assert_eq!(
        invalid_status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{invalid:?}"
    );
    assert_eq!(invalid["detail"], "Validation failed");

    let count: i64 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1, "merge and rejected writes must leave one thread");
}

#[tokio::test]
async fn create_v2_assigns_mapped_and_unmapped_series_to_their_owners() {
    let ctx = setup("lcv2owners").await;
    let (other_token, other_csrf, other_id) = second_user(&ctx).await;

    let (mapped_status, _, mapped) = send_with_headers(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/threads",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "title": "Mapped Series",
                    "issues_remaining": 6,
                "manual_creator_credits": [{"name": "Brian K. Vaughan", "roles": ["Writer"]}]
            })),
        ),
    )
    .await;
    assert_eq!(mapped_status, StatusCode::CREATED, "{mapped:?}");
    assert_eq!(
        mapped["manual_creator_credits"],
        json!([{"name": "Brian K. Vaughan", "roles": ["Writer"]}])
    );
    let mapped_id = mapped["id"].as_i64().unwrap() as i32;

    let (unmapped_status, _, unmapped) = send_with_headers(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/threads",
            &other_token,
            &other_csrf,
            Some(json!({"title": "Unmapped Series", "issues_remaining": 2})),
        ),
    )
    .await;
    assert_eq!(unmapped_status, StatusCode::CREATED, "{unmapped:?}");
    let unmapped_id = unmapped["id"].as_i64().unwrap() as i32;
    assert_ne!(mapped_id, unmapped_id);

    let conn = ctx.state.pool.get().await.unwrap();
    let owners: Vec<i32> = conn
        .query(
            "SELECT user_id FROM threads WHERE id = ANY($1) ORDER BY id",
            &[&vec![mapped_id, unmapped_id]],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(owners, vec![ctx.user_id, other_id]);

    let (_, _, own) = send_with_headers(
        &ctx.state,
        authed("GET", "/api/v2/threads", &ctx.token, &ctx.csrf, None),
    )
    .await;
    let visible: Vec<i32> = own["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["id"].as_i64().unwrap() as i32)
        .collect();
    assert_eq!(
        visible,
        vec![mapped_id],
        "the v2 collection must stay owner-scoped"
    );
}

// ---------------------------------------------------------------------------
// update
// ---------------------------------------------------------------------------

#[tokio::test]
async fn update_applies_partial_fields_and_explicit_null_notes() {
    let ctx = setup("lcupdate").await;
    let id = seed_thread(&ctx, ctx.user_id, "Before", "active", 1, 2).await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute("UPDATE threads SET notes = 'old' WHERE id = $1", &[&id])
        .await
        .unwrap();
    let path = format!("/api/v2/threads/{id}");
    let (status, body) = call(
        &ctx,
        "PATCH",
        &path,
        Some(json!({"title": "After", "is_test": true,
                    "manual_creator_credits": [{"name": "Ed", "roles": []}]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["title"], "After");
    assert!(
        body.get("format").is_none(),
        "retired format must not be serialized"
    );
    assert_eq!(body["is_test"], true);
    assert_eq!(body["notes"], "old", "omitted notes stay untouched");
    assert_eq!(
        body["manual_creator_credits"],
        json!([{"name": "Ed", "roles": []}])
    );

    let (_, cleared) = call(&ctx, "PATCH", &path, Some(json!({"notes": null}))).await;
    assert_eq!(cleared["notes"], Value::Null, "explicit null clears notes");
    let (_, blank) = call(&ctx, "PATCH", &path, Some(json!({"notes": "   "}))).await;
    assert_eq!(
        blank["notes"],
        Value::Null,
        "blank notes are stored as NULL"
    );
}

#[tokio::test]
async fn update_issues_remaining_zero_completes_and_positive_requeues_at_the_end() {
    let ctx = setup("lcflip").await;
    let a = seed_thread(&ctx, ctx.user_id, "A", "active", 1, 3).await;
    let b = seed_thread(&ctx, ctx.user_id, "B", "active", 2, 3).await;
    let c = seed_thread(&ctx, ctx.user_id, "C", "active", 3, 3).await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET queue_position_is_manual = true WHERE id = $1",
            &[&b],
        )
        .await
        .unwrap();

    let (status, body) = call(
        &ctx,
        "PATCH",
        &format!("/api/v2/threads/{b}"),
        Some(json!({"issues_remaining": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "completed");
    assert_eq!(body["queue_position"], 0);
    assert_eq!(body["issues_remaining"], 0);
    assert_eq!(
        thread_row(&ctx, b).await.unwrap(),
        ("completed".into(), 0, false)
    );
    assert_eq!(
        active_positions(&ctx, ctx.user_id).await,
        vec![(a, 1), (c, 2)]
    );

    let (status, body) = call(
        &ctx,
        "PATCH",
        &format!("/api/v2/threads/{b}"),
        Some(json!({"issues_remaining": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "active");
    assert_eq!(body["queue_position"], 3);
    assert_eq!(
        active_positions(&ctx, ctx.user_id).await,
        vec![(a, 1), (c, 2), (b, 3)]
    );
}

#[tokio::test]
async fn update_leaves_excluded_status_and_tracked_counters_alone() {
    let ctx = setup("lcexcl").await;
    let excluded = seed_thread(&ctx, ctx.user_id, "Gone", "excluded", 0, 4).await;
    let (_, body) = call(
        &ctx,
        "PATCH",
        &format!("/api/v2/threads/{excluded}"),
        Some(json!({"issues_remaining": 0})),
    )
    .await;
    assert_eq!(
        body["status"], "excluded",
        "derived status never ends an exclusion"
    );
    assert_eq!(body["issues_remaining"], 0);

    let tracked = seed_thread(&ctx, ctx.user_id, "Tracked", "active", 1, 0).await;
    track(&ctx, tracked, &["read", "unread", "unread"]).await;
    let (_, body) = call(
        &ctx,
        "PATCH",
        &format!("/api/v2/threads/{tracked}"),
        Some(json!({"issues_remaining": 99})),
    )
    .await;
    assert_eq!(
        body["issues_remaining"], 2,
        "tracked threads ignore manual counters"
    );
    assert_eq!(body["next_unread_issue_number"], "2");
}

#[tokio::test]
async fn update_partial_put_preserves_untouched_fields_under_concurrency() {
    let ctx = setup("lcuppartial").await;
    let id = seed_thread(&ctx, ctx.user_id, "Original", "active", 1, 5).await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute("UPDATE threads SET notes = 'keep-me' WHERE id = $1", &[&id])
        .await
        .unwrap();
    let path = format!("/api/v2/threads/{id}");
    let (a, b) = tokio::join!(
        call(&ctx, "PATCH", &path, Some(json!({"title": "Renamed"}))),
        call(&ctx, "PATCH", &path, Some(json!({"notes": "changed"}))),
    );
    assert_eq!(a.0, StatusCode::OK, "{:?}", a.1);
    assert_eq!(b.0, StatusCode::OK, "{:?}", b.1);
    let (_, body) = call(&ctx, "PATCH", &path, Some(json!({}))).await;
    assert_eq!(body["title"], "Renamed");
    assert_eq!(body["notes"], "changed");
    assert_eq!(body["status"], "active");
    assert_eq!(body["queue_position"], 1);
    assert_eq!(body["issues_remaining"], 5);
    assert!(
        body.get("format").is_none(),
        "retired format must not be serialized"
    );
}

/// Independent update-vs-exclude raced pairs per run. Each round seeds a
/// fresh thread and races the two writers on it, so a lock-ordering
/// deadlock surfaces in any round; the count is the scenario shape, not a
/// wait bound.
const UPDATE_EXCLUDE_RACE_ROUNDS: usize = 5;

#[tokio::test]
async fn update_and_exclude_do_not_deadlock() {
    for _ in 0..UPDATE_EXCLUDE_RACE_ROUNDS {
        let ctx = setup("lcupexdead").await;
        let id = seed_thread(&ctx, ctx.user_id, "Contended", "active", 1, 5).await;
        let update = {
            let state = ctx.state.clone();
            let token = ctx.token.clone();
            let csrf = ctx.csrf.clone();
            tokio::spawn(async move {
                send(
                    &state,
                    authed(
                        "PATCH",
                        &format!("/api/v2/threads/{id}"),
                        &token,
                        &csrf,
                        Some(json!({"issues_remaining": 3})),
                    ),
                )
                .await
            })
        };
        let exclude = {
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
                        Some(json!({"thread_ids": [id]})),
                    ),
                )
                .await
            })
        };
        let (u, e) = tokio::join!(update, exclude);
        let (u_status, u_body) = u.expect("update task");
        let (e_status, e_body) = e.expect("exclude task");
        assert_ne!(
            u_status,
            StatusCode::INTERNAL_SERVER_ERROR,
            "update deadlocked or errored: {u_status} {u_body:?}"
        );
        assert_ne!(
            e_status,
            StatusCode::INTERNAL_SERVER_ERROR,
            "exclude deadlocked or errored: {e_status} {e_body:?}"
        );
        assert!(
            matches!(u_status, StatusCode::OK | StatusCode::BAD_REQUEST),
            "unexpected update status: {u_status} {u_body:?}"
        );
        assert!(
            matches!(e_status, StatusCode::OK | StatusCode::BAD_REQUEST),
            "unexpected exclude status: {e_status} {e_body:?}"
        );
    }
}

#[tokio::test]
async fn update_validation_and_isolation() {
    let ctx = setup("lcupvalid").await;
    let (other_token, other_csrf, other_id) = second_user(&ctx).await;
    let theirs = seed_thread(&ctx, other_id, "Theirs", "active", 1, 2).await;
    let (status, body) = call(
        &ctx,
        "PATCH",
        &format!("/api/v2/threads/{theirs}"),
        Some(json!({"title": "stolen"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert_eq!(body["detail"], format!("Thread {theirs} not found"));
    let (_, unchanged) = send(
        &ctx.state,
        authed(
            "PATCH",
            &format!("/api/v2/threads/{theirs}"),
            &other_token,
            &other_csrf,
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(unchanged["title"], "Theirs");

    let mine = seed_thread(&ctx, ctx.user_id, "Mine", "active", 1, 2).await;
    let (status, body) = call(
        &ctx,
        "PATCH",
        "/api/v2/threads/not-a-number",
        Some(json!({"title": "x".repeat(201), "issues_remaining": -4})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<&str> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        vec!["path.thread_id", "body.title", "body.issues_remaining"]
    );
    let (_, still) = call(
        &ctx,
        "PATCH",
        &format!("/api/v2/threads/{mine}"),
        Some(json!({})),
    )
    .await;
    assert_eq!(still["title"], "Mine");
}

// Series delete is retired and unregistered (#6742); the 405 and history
// preservation are covered in `thread_delete_v1_http.rs`.

// ---------------------------------------------------------------------------
// retired v1 lifecycle writers
// ---------------------------------------------------------------------------

/// #5934: the v1 Thread exclude/restore/reactivate writers are retired. Their
/// canonical replacements are `POST /api/v2/queue-exclusions`,
/// `POST /api/v2/queue-exclusions/restore` and
/// `POST /api/v2/threads/{thread_id}:reactivate`. The legacy URLs must
/// terminate at the inner router's JSON 404 and must not mutate the thread.
#[tokio::test]
async fn retired_v1_lifecycle_writers_return_json_404_without_mutation() {
    let ctx = setup("lcretired").await;
    let active = seed_thread(&ctx, ctx.user_id, "Active", "active", 1, 2).await;
    let completed = seed_thread(&ctx, ctx.user_id, "Completed", "completed", 0, 0).await;
    let active_before = thread_row(&ctx, active).await.unwrap();
    let completed_before = thread_row(&ctx, completed).await.unwrap();

    let requests = [
        ("POST", format!("/api/v1/threads/{active}/exclude"), None),
        ("POST", format!("/api/v1/threads/{active}/restore"), None),
        (
            "POST",
            "/api/v1/threads/reactivate".to_string(),
            Some(json!({"thread_id": completed, "issues_to_add": 2})),
        ),
    ];
    for (method, path, body) in requests {
        let (status, response) = call(&ctx, method, &path, body).await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "{method} {path}: {response:?}"
        );
        assert_eq!(response["detail"], "Not Found", "{method} {path}");
    }

    // The reactivate tombstone must answer 404 before any auth extractor:
    // the still-owned POST /api/v1/threads/{thread_id} action dispatcher
    // would otherwise answer 401 for an anonymous request.
    let anonymous = Request::builder()
        .method("POST")
        .uri("/api/v1/threads/reactivate")
        .body(Body::empty())
        .unwrap();
    let (status, response) = send(&ctx.state, anonymous).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response:?}");
    assert_eq!(response["detail"], "Not Found");

    assert_eq!(thread_row(&ctx, active).await.unwrap(), active_before);
    assert_eq!(thread_row(&ctx, completed).await.unwrap(), completed_before);
}

/// #5972: the obsolete v1 thread detail/completed/excluded/stale reads are
/// retired. Their canonical replacements are `GET /api/v2/threads/{thread_id}`
/// and `GET /api/v2/threads?collection=completed|excluded|stale`.
#[tokio::test]
async fn retired_v1_thread_reads_return_json_404() {
    let ctx = setup("lcretiredreads").await;
    let thread = seed_thread(&ctx, ctx.user_id, "Retired Read", "active", 1, 1).await;
    let paths = [
        format!("/api/v1/threads/{thread}"),
        "/api/v1/threads/completed/threads".to_string(),
        "/api/v1/threads/excluded/threads".to_string(),
        "/api/v1/threads/stale".to_string(),
    ];
    for path in &paths {
        let (status, response) = call(&ctx, "GET", path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "GET {path}: {response:?}");
        assert_eq!(response["detail"], "Not Found", "GET {path}");
    }

    // The tombstones answer before authentication: the still-owned POST action
    // dispatcher on the detail path must not turn the retired GET into a 401.
    for path in &paths {
        let (status, response) = send(
            &ctx.state,
            Request::builder()
                .method("GET")
                .uri(path.as_str())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "anonymous GET {path}: {response:?}"
        );
        assert_eq!(response["detail"], "Not Found", "anonymous GET {path}");
    }
}

// ---------------------------------------------------------------------------
// stale
// ---------------------------------------------------------------------------

#[tokio::test]
async fn stale_lists_old_unblocked_threads_oldest_first_ignoring_legacy_snoozes() {
    let ctx = setup("lcstale").await;
    let (_, _, other_id) = second_user(&ctx).await;
    let never = seed_thread(&ctx, ctx.user_id, "Never Read", "active", 1, 2).await;
    let old = seed_thread(&ctx, ctx.user_id, "Old", "active", 2, 2).await;
    let older = seed_thread(&ctx, ctx.user_id, "Older", "active", 3, 2).await;
    let fresh = seed_thread(&ctx, ctx.user_id, "Fresh", "active", 4, 2).await;
    let blocked = seed_thread(&ctx, ctx.user_id, "Blocked", "active", 5, 2).await;
    let snoozed = seed_thread(&ctx, ctx.user_id, "Snoozed", "active", 6, 2).await;
    let inactive = seed_thread(&ctx, ctx.user_id, "Done", "completed", 0, 0).await;
    let theirs = seed_thread(&ctx, other_id, "Theirs", "active", 1, 2).await;
    // The blocked row is now held by an authored reader prerequisite, not by
    // a stored flag; the prerequisite is fresh so it is not itself stale.
    let prerequisite = seed_thread(&ctx, ctx.user_id, "Prerequisite", "active", 7, 0).await;
    let prerequisite_issues = track(&ctx, prerequisite, &["unread"]).await;
    let blocked_issues = track(&ctx, blocked, &["unread"]).await;
    // The v2 stale collection uses the canonical Option E candidate
    // projection, so a series needs a real unread issue row to be eligible.
    for id in [never, old, older, snoozed, fresh] {
        track(&ctx, id, &["unread"]).await;
    }
    let pool = ctx.state.pool.get().await.unwrap();
    pool.execute(
        "UPDATE threads SET last_activity_at = NOW() WHERE id = $1",
        &[&prerequisite],
    )
    .await
    .unwrap();
    for (id, days) in [
        (old, 40),
        (older, 90),
        (blocked, 90),
        (snoozed, 90),
        (inactive, 90),
        (theirs, 90),
    ] {
        pool.execute(
            "UPDATE threads SET last_activity_at = NOW() - make_interval(days => $2::int) WHERE id = $1",
            &[&id, &days],
        )
        .await
        .unwrap();
    }
    pool.execute(
        "UPDATE threads SET last_activity_at = NOW() - interval '1 day' WHERE id = $1",
        &[&fresh],
    )
    .await
    .unwrap();
    pool.execute(
        "INSERT INTO dependencies
            (source_issue_id, target_issue_id, origin, classification, provenance, created_at)
         VALUES ($1, $2, 'reader', 'A', 'Reader-authored through Dependency Builder', NOW())",
        &[&prerequisite_issues[0], &blocked_issues[0]],
    )
    .await
    .unwrap();
    drop(pool);

    let (status, body) = call(&ctx, "GET", "/api/v2/threads?collection=stale", None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let stale = body["threads"].as_array().unwrap();
    let ids: Vec<i64> = stale.iter().map(|t| t["id"].as_i64().unwrap()).collect();
    assert_eq!(
        ids,
        vec![never as i64, older as i64, snoozed as i64, old as i64],
        "NULL activity first, then oldest; blocked/fresh/foreign excluded. \
         Browser-only snoozes are not server state (#6029)"
    );
    assert_eq!(stale[0]["queue_position"], 1);
    assert!(stale[1]["last_activity_at"]
        .as_str()
        .unwrap()
        .ends_with('Z'));

    let (_, wider) = call(
        &ctx,
        "GET",
        "/api/v2/threads?collection=stale&days=60&page_size=1",
        None,
    )
    .await;
    assert_eq!(wider["threads"].as_array().unwrap().len(), 1);
    assert_eq!(wider["threads"][0]["id"], never);
}

#[tokio::test]
async fn stale_rejects_invalid_parameters() {
    let ctx = setup("lcstalebad").await;
    // A non-numeric `days` is rejected by query deserialization.
    let (status, _) = call(
        &ctx,
        "GET",
        "/api/v2/threads?collection=stale&days=abc",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for query in ["page_size=0", "page_size=201"] {
        let (status, body) = call(
            &ctx,
            "GET",
            &format!("/api/v2/threads?collection=stale&{query}"),
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{query}: {body:?}"
        );
        assert_eq!(body["detail"], "page_size must be between 1 and 200");
    }
    // An out-of-range `days` cannot wrap into a zero or negative SQL interval.
    for days in ["0", "3651", "-1"] {
        let (status, body) = call(
            &ctx,
            "GET",
            &format!("/api/v2/threads?collection=stale&days={days}"),
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "days={days}: {body:?}"
        );
        assert_eq!(body["detail"], "days must be between 1 and 3650");
    }
}

/// Production fixture: `stale` must not report a
/// canonically blocked thread just because its stored flag is false (#5525 A16).
#[tokio::test]
async fn stale_uses_canonical_eligibility_without_a_mode_switch() {
    let ctx = setup("lcstalecanon").await;
    let source = seed_thread(&ctx, ctx.user_id, "Prerequisite Series", "active", 1, 0).await;
    let source_issues = track(&ctx, source, &["unread"]).await;
    let blocked = seed_thread(&ctx, ctx.user_id, "Canonically Blocked", "active", 2, 0).await;
    let blocked_issues = track(&ctx, blocked, &["unread"]).await;
    let allowed = seed_thread(&ctx, ctx.user_id, "Canonically Eligible", "active", 3, 0).await;
    track(&ctx, allowed, &["unread"]).await;

    let pool = ctx.state.pool.get().await.unwrap();
    pool.execute(
        "INSERT INTO dependencies
            (source_issue_id, target_issue_id, origin, classification, provenance, created_at)
         VALUES ($1, $2, 'reader', 'A', 'Reader-authored through Dependency Builder', NOW())",
        &[&source_issues[0], &blocked_issues[0]],
    )
    .await
    .unwrap();
    for id in [source, blocked, allowed] {
        pool.execute(
            "UPDATE threads SET last_activity_at = NOW() - interval '60 days' WHERE id = $1",
            &[&id],
        )
        .await
        .unwrap();
    }
    let stored_blocked: bool = pool
        .query_one("SELECT is_blocked FROM threads WHERE id = $1", &[&blocked])
        .await
        .unwrap()
        .get(0);
    assert!(!stored_blocked, "the stale flag must not be the authority");
    drop(pool);

    let (status, body) = call(&ctx, "GET", "/api/v2/threads?collection=stale", None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let ids: Vec<i64> = body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["id"].as_i64().unwrap())
        .collect();
    assert!(
        ids.contains(&(allowed as i64)),
        "eligible stale thread must be listed: {body:?}"
    );
    assert!(
        !ids.contains(&(blocked as i64)),
        "canonically blocked thread must not be listed: {body:?}"
    );
}

#[tokio::test]
async fn queue_list_filtered_count_covers_search_sort_and_cursor_pages() {
    let ctx = setup("lcqueuecount").await;
    let (_, _, other_id) = second_user(&ctx).await;
    seed_thread(&ctx, other_id, "Alpha Other", "active", 1, 1).await;
    seed_thread(&ctx, ctx.user_id, "Alpha One", "active", 1, 1).await;
    seed_thread(&ctx, ctx.user_id, "Alpha Two", "active", 2, 1).await;
    seed_thread(&ctx, ctx.user_id, "Beta", "active", 3, 1).await;
    seed_thread(&ctx, ctx.user_id, "Alpha Complete", "completed", 0, 0).await;

    let (status, first) = call(
        &ctx,
        "GET",
        "/api/v2/threads?search=ALPHA&sort=title&page_size=1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    assert_eq!(first["active_count"], 3);
    assert_eq!(first["filtered_count"], 2);
    assert_eq!(first["threads"].as_array().unwrap().len(), 1);
    let token = first["next_page_token"].as_str().unwrap().to_string();

    let (status, second) = call(
        &ctx,
        "GET",
        &format!("/api/v2/threads?search=ALPHA&sort=title&page_token={token}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second:?}");
    assert_eq!(second["active_count"], 3);
    assert_eq!(second["filtered_count"], 2);
    assert_eq!(second["threads"].as_array().unwrap().len(), 1);
    assert_eq!(second["next_page_token"], Value::Null);

    for sort in ["position", "created"] {
        let (status, page) = call(
            &ctx,
            "GET",
            &format!("/api/v2/threads?search=alpha&sort={sort}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{sort}: {page:?}");
        assert_eq!(page["active_count"], 3);
        assert_eq!(page["filtered_count"], 2);
        assert_eq!(page["threads"].as_array().unwrap().len(), 2);
    }

    let (_, unfiltered) = call(&ctx, "GET", "/api/v2/threads?page_size=1", None).await;
    assert_eq!(unfiltered["active_count"], 3);
    assert_eq!(unfiltered["filtered_count"], 3);
    assert_eq!(unfiltered["threads"].as_array().unwrap().len(), 1);

    let (_, empty) = call(&ctx, "GET", "/api/v2/threads?search=no-match", None).await;
    assert_eq!(empty["active_count"], 3);
    assert_eq!(empty["filtered_count"], 0);
    assert_eq!(empty["threads"], json!([]));
    assert_eq!(empty["next_page_token"], Value::Null);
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
        let (status, body) = call(&ctx, "GET", &format!("/api/v2/threads?search={query}"), None).await;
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
        let (status, body) = call(&ctx, "GET", &format!("/api/v2/threads?search={query}"), None).await;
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
    let (status, body) = call(&ctx, "GET", "/api/v2/threads?search=star%20lord", None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let ids: Vec<i64> = body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![star as i64], "a spaced query must find the Star-Lord series");

    for query in ["nope", "!!!", "-"] {
        let (status, body) = call(&ctx, "GET", &format!("/api/v2/threads?search={query}"), None).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body:?}");
        assert_eq!(body["threads"], json!([]), "query {query} must match nothing");
        assert_eq!(body["filtered_count"], 0, "query {query} count");
    }
}

// ---------------------------------------------------------------------------
// excluded list
// ---------------------------------------------------------------------------

#[tokio::test]
async fn excluded_list_is_owner_scoped_paginated_and_searchable() {
    let ctx = setup("lcexlist").await;
    let (_, _, other_id) = second_user(&ctx).await;
    seed_thread(&ctx, other_id, "Theirs Excluded", "excluded", 0, 1).await;
    let alpha = seed_thread(&ctx, ctx.user_id, "Alpha", "excluded", 0, 1).await;
    let bravo = seed_thread(&ctx, ctx.user_id, "Bravo Saga", "excluded", 0, 1).await;
    let charlie = seed_thread(&ctx, ctx.user_id, "Charlie", "excluded", 0, 1).await;
    seed_thread(&ctx, ctx.user_id, "Active", "active", 1, 1).await;

    let (status, page) = call(
        &ctx,
        "GET",
        "/api/v2/threads?collection=excluded&sort=title&page_size=2",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page:?}");
    assert_eq!(
        keys(&page),
        vec!["active_count", "next_page_token", "threads"]
    );
    assert_eq!(page["active_count"], 0);
    let titles: Vec<&str> = page["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, vec!["Alpha", "Bravo Saga"]);
    assert_eq!(page["threads"][0]["queue_position"], 0);
    assert_eq!(page["threads"][0]["status"], "excluded");
    let token = page["next_page_token"].as_str().unwrap().to_string();
    let (status, second) = call(
        &ctx,
        "GET",
        &format!("/api/v2/threads?collection=excluded&sort=title&page_size=2&page_token={token}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second:?}");
    assert_eq!(second["threads"][0]["id"], charlie);
    assert_eq!(second["next_page_token"], Value::Null);

    let (_, searched) = call(
        &ctx,
        "GET",
        "/api/v2/threads?collection=excluded&search=saga",
        None,
    )
    .await;
    assert_eq!(searched["threads"].as_array().unwrap().len(), 1);
    assert_eq!(searched["threads"][0]["id"], bravo);

    // `position` is read as `created` (newest first).
    let (_, created) = call(
        &ctx,
        "GET",
        "/api/v2/threads?collection=excluded&sort=position",
        None,
    )
    .await;
    assert_eq!(created["threads"][0]["id"], charlie);
    assert_eq!(created["threads"][2]["id"], alpha);

    // A token minted for one sort is rejected for another.
    let (status, mismatch) = call(
        &ctx,
        "GET",
        &format!("/api/v2/threads?collection=excluded&sort=created&page_token={token}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{mismatch:?}");
}

#[tokio::test]
async fn excluded_list_rejects_invalid_parameters() {
    let ctx = setup("lcexbad").await;
    let (status, body) = call(
        &ctx,
        "GET",
        "/api/v2/threads?collection=excluded&sort=bogus",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["detail"],
        "sort must be one of: position, title, created"
    );
    for query in ["page_size=0", "page_size=201", "search="] {
        let (status, body) = call(
            &ctx,
            "GET",
            &format!("/api/v2/threads?collection=excluded&{query}"),
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{query}: {body:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// check-duplicates (canonical v2 advisory custom method)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn check_duplicates_reports_volume_and_title_matches_for_the_owner_only() {
    let ctx = setup("lcdup").await;
    let (_, _, other_id) = second_user(&ctx).await;
    let same_volume =
        seed_thread(&ctx, ctx.user_id, "Totally Different Name", "active", 1, 2).await;
    let similar = seed_thread(&ctx, ctx.user_id, "Amazing Spider-Man", "active", 2, 4).await;
    let exact = seed_thread(&ctx, ctx.user_id, "spider man", "completed", 0, 0).await;
    seed_thread(&ctx, ctx.user_id, "Unrelated Title", "active", 3, 1).await;
    seed_thread(&ctx, other_id, "Spider-Man", "active", 1, 9).await;
    let pool = ctx.state.pool.get().await.unwrap();
    let identity: i32 = pool
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json,
                                              created_at, updated_at)
             VALUES ('comicvine', 'series', '4050', $1, NOW(), NOW()) RETURNING id",
            &[&json!({"start_year": "1963"})],
        )
        .await
        .unwrap()
        .get(0);
    pool.execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status,
                                                      created_at, updated_at)
         VALUES ($1, $2, 'confirmed', NOW(), NOW())",
        &[&same_volume, &identity],
    )
    .await
    .unwrap();
    drop(pool);

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "Spider-Man", "comicvine_volume_id": 4050})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let matches = body["matches"].as_array().unwrap();
    let summary: Vec<(i64, &str)> = matches
        .iter()
        .map(|m| {
            (
                m["thread_id"].as_i64().unwrap(),
                m["match_type"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (same_volume as i64, "same_comicvine_volume"),
            (exact as i64, "similar_title"),
            (similar as i64, "similar_title"),
        ]
    );
    assert_eq!(
        keys(&matches[0]),
        vec![
            "comicvine_volume_id",
            "issues_remaining",
            "match_type",
            "start_year",
            "status",
            "thread_id",
            "title",
            "total_issues"
        ]
    );
    assert_eq!(matches[0]["comicvine_volume_id"], 4050);
    assert_eq!(matches[0]["start_year"], 1963);
    assert_eq!(matches[1]["status"], "completed");
    assert_eq!(matches[2]["issues_remaining"], 4);

    let (_, excluded) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "Spider-Man", "exclude_thread_id": exact})),
    )
    .await;
    let ids: Vec<i64> = excluded["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["thread_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![similar as i64]);

    let (status, invalid) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "", "comicvine_volume_id": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{invalid:?}");
    let invalid_errors: Vec<(&str, &str)> = invalid["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| {
            (
                error["field"].as_str().unwrap(),
                error["type"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        invalid_errors,
        vec![
            ("body.title", "string_too_short"),
            ("body.comicvine_volume_id", "greater_than"),
        ],
        "retired format must not contribute a validation error: {invalid:?}"
    );
}

/// The canonical v2 advisory custom method (#5705) must keep the exact-ID,
/// title, exclude-self and owner-scoping behavior of the check it
/// replaces, report both mapped and unmapped matches, and leave the
/// `GET /api/v2/threads` search/filter contract untouched.
#[tokio::test]
async fn check_duplicates_v2_is_scoped_mapped_unmapped_and_excludes_self() {
    let ctx = setup("lcdupv2").await;
    let (_, _, other_id) = second_user(&ctx).await;
    let mapped = seed_thread(&ctx, ctx.user_id, "Unrelated Name", "active", 1, 2).await;
    let similar = seed_thread(&ctx, ctx.user_id, "Amazing Spider-Man", "active", 2, 4).await;
    let renamed = seed_thread(&ctx, ctx.user_id, "Amazing Spider-Man", "active", 3, 1).await;
    // Identical title belonging to another reader must never be returned.
    seed_thread(&ctx, other_id, "Amazing Spider-Man", "active", 1, 9).await;
    let pool = ctx.state.pool.get().await.unwrap();
    let identity: i32 = pool
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json,
                                              created_at, updated_at)
             VALUES ('comicvine', 'series', '4050', $1, NOW(), NOW()) RETURNING id",
            &[&json!({"start_year": "1963"})],
        )
        .await
        .unwrap()
        .get(0);
    pool.execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status,
                                                      created_at, updated_at)
         VALUES ($1, $2, 'confirmed', NOW(), NOW())",
        &[&mapped, &identity],
    )
    .await
    .unwrap();
    drop(pool);

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({
            "title": "Amazing Spider-Man",
            "comicvine_volume_id": 4050,
            "exclude_thread_id": renamed,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let matches = body["matches"].as_array().unwrap();
    let summary: Vec<(i64, &str)> = matches
        .iter()
        .map(|m| {
            (
                m["thread_id"].as_i64().unwrap(),
                m["match_type"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (mapped as i64, "same_comicvine_volume"),
            (similar as i64, "similar_title"),
        ],
        "mapped match first, self excluded, other reader invisible: {body:?}"
    );
    assert_eq!(matches[0]["title"], "Unrelated Name");
    assert_eq!(matches[0]["comicvine_volume_id"], 4050);
    assert_eq!(matches[0]["start_year"], 1963);
    assert_eq!(matches[1]["comicvine_volume_id"], Value::Null);
    assert_eq!(matches[1]["start_year"], Value::Null);

    // Without a volume, the mapped series no longer matches; the renamed
    // thread still never warns about itself.
    let (_, by_title) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({
            "title": "Amazing Spider-Man",
            "exclude_thread_id": renamed,
        })),
    )
    .await;
    let ids: Vec<i64> = by_title["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["thread_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![similar as i64], "{by_title:?}");

    // A candidate with no possible duplicate returns an empty result, not an
    // omitted field or an error.
    let (_, no_match) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "An utterly different series"})),
    )
    .await;
    assert_eq!(no_match["matches"], json!([]), "{no_match:?}");

    let (status, invalid) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "", "comicvine_volume_id": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{invalid:?}");

    // The custom method is additive: the v2 collection read keeps its search
    // and filter behavior on the same `threads` resource family.
    let (status, page) = call(&ctx, "GET", "/api/v2/threads?search=Amazing", None).await;
    assert_eq!(status, StatusCode::OK, "{page:?}");
    assert_eq!(page["filtered_count"], 2);
    let listed: Vec<i64> = page["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["id"].as_i64().unwrap())
        .collect();
    assert!(listed.contains(&(similar as i64)), "{page:?}");
    assert!(listed.contains(&(renamed as i64)), "{page:?}");
}

/// The advisory result is bounded even when many owned titles resemble the
/// candidate; a single v2 request can never return an unbounded payload.
#[tokio::test]
async fn check_duplicates_v2_caps_matches_at_five() {
    let ctx = setup("lcdupv2cap").await;
    for position in 1..=7 {
        seed_thread(
            &ctx,
            ctx.user_id,
            "Amazing Spider-Man",
            "active",
            position,
            1,
        )
        .await;
    }

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({"title": "Amazing Spider-Man"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["matches"].as_array().unwrap().len(), 5, "{body:?}");
}

/// The v2 contract promises at most five matches even for exact ComicVine
/// matches: one confirmed series mapping can exist on several owned historical
/// threads. The cap must keep the lowest thread IDs, exclude a named thread,
/// and never displace an exact match with a similar-title match (#5705).
#[tokio::test]
async fn check_duplicates_v2_caps_exact_volume_matches_at_five() {
    let ctx = setup("lcdupv2exact").await;
    let pool = ctx.state.pool.get().await.unwrap();
    let identity: i32 = pool
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json,
                                              created_at, updated_at)
             VALUES ('comicvine', 'series', '4050', $1, NOW(), NOW()) RETURNING id",
            &[&json!({"start_year": "1963"})],
        )
        .await
        .unwrap()
        .get(0);
    let mut mapped = Vec::new();
    for position in 1..=7 {
        let thread_id = seed_thread(
            &ctx,
            ctx.user_id,
            &format!("Unrelated historical volume {position}"),
            "active",
            position,
            1,
        )
        .await;
        pool.execute(
            "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status,
                                                          created_at, updated_at)
             VALUES ($1, $2, 'confirmed', NOW(), NOW())",
            &[&thread_id, &identity],
        )
        .await
        .unwrap();
        mapped.push(thread_id);
    }
    drop(pool);
    // An unmapped title match would otherwise be reported; exact matches must
    // take precedence over it even when more than five of them exist.
    seed_thread(&ctx, ctx.user_id, "Amazing Spider-Man", "active", 8, 2).await;

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({
            "title": "Amazing Spider-Man",
            "comicvine_volume_id": 4050,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let matches = body["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 5, "{body:?}");
    let summary: Vec<(i64, &str)> = matches
        .iter()
        .map(|m| {
            (
                m["thread_id"].as_i64().unwrap(),
                m["match_type"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        mapped[..5]
            .iter()
            .map(|id| (*id as i64, "same_comicvine_volume"))
            .collect::<Vec<_>>(),
        "lowest five exact matches must win, ordered by thread id: {body:?}"
    );

    // Excluding the lowest exact match promotes the next one, still capped at
    // five; the similar-title candidate remains outside the bounded result.
    let (_, excluded) = call(
        &ctx,
        "POST",
        "/api/v2/threads:checkDuplicates",
        Some(json!({
            "title": "Amazing Spider-Man",
            "comicvine_volume_id": 4050,
            "exclude_thread_id": mapped[0],
        })),
    )
    .await;
    let excluded_matches = excluded["matches"].as_array().unwrap();
    assert_eq!(excluded_matches.len(), 5, "{excluded:?}");
    let ids: Vec<i64> = excluded_matches
        .iter()
        .map(|m| m["thread_id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        ids,
        mapped[1..6].iter().map(|id| *id as i64).collect::<Vec<_>>(),
        "exclude-self must apply before the exact-match cap: {excluded:?}"
    );
    assert!(
        excluded_matches
            .iter()
            .all(|m| m["match_type"] == "same_comicvine_volume"),
        "an exact match must never be displaced by a similar-title match: {excluded:?}"
    );
}

// ---------------------------------------------------------------------------
// groups:batch
// ---------------------------------------------------------------------------

#[tokio::test]
async fn groups_batch_maps_threads_to_groups_in_request_order() {
    let ctx = setup("lcgroups").await;
    let (_, _, other_id) = second_user(&ctx).await;
    let first = seed_thread(&ctx, ctx.user_id, "First", "active", 1, 2).await;
    let second = seed_thread(&ctx, ctx.user_id, "Second", "active", 2, 2).await;
    let lonely = seed_thread(&ctx, ctx.user_id, "Lonely", "active", 3, 2).await;
    let issue = seed_issue(&ctx, second, "1", 1, "unread").await;
    let theirs = seed_thread(&ctx, other_id, "Theirs", "active", 1, 2).await;
    let pool = ctx.state.pool.get().await.unwrap();
    let zeta: i32 = pool
        .query_one(
            "INSERT INTO dependency_groups (user_id, name, created_at)
             VALUES ($1, 'Zeta Crossover', NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let alpha: i32 = pool
        .query_one(
            "INSERT INTO dependency_groups (user_id, name, created_at)
             VALUES ($1, 'Alpha Crossover', NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    let foreign: i32 = pool
        .query_one(
            "INSERT INTO dependency_groups (user_id, name, created_at)
             VALUES ($1, 'Foreign', NOW()) RETURNING id",
            &[&other_id],
        )
        .await
        .unwrap()
        .get(0);
    for (group, thread, issue_id) in [
        (zeta, Some(first), None),
        (alpha, Some(first), None),
        (alpha, None, Some(issue)),
        (foreign, Some(first), None),
    ] {
        pool.execute(
            "INSERT INTO dependency_group_memberships (group_id, thread_id, issue_id)
             VALUES ($1, $2, $3)",
            &[&group, &thread, &issue_id],
        )
        .await
        .unwrap();
    }
    drop(pool);

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/reading-order-groups:resolveMemberships",
        Some(json!({"thread_ids": [second, first, first, lonely]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        serde_json::to_string(&body).unwrap(),
        // `serde_json::Value` objects sort keys; assert content instead of order.
        serde_json::to_string(&json!({
            first.to_string(): [
                {"id": alpha, "name": "Alpha Crossover"},
                {"id": zeta, "name": "Zeta Crossover"}
            ],
            lonely.to_string(): [],
            second.to_string(): [{"id": alpha, "name": "Alpha Crossover"}],
        }))
        .unwrap()
    );

    // Raw wire order is the (deduplicated) request order.
    let response = router(ctx.state.clone())
        .oneshot(authed(
            "POST",
            "/api/v2/reading-order-groups:resolveMemberships",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [second, first, first, lonely]})),
        ))
        .await
        .unwrap();
    let raw = String::from_utf8(
        to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    let positions: Vec<usize> = [second, first, lonely]
        .iter()
        .map(|id| raw.find(&format!("\"{id}\":")).unwrap())
        .collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{raw}");

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/reading-order-groups:resolveMemberships",
        Some(json!({"thread_ids": [first, theirs]})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert_eq!(body["detail"], format!("Thread {theirs} not found"));

    let (status, body) = call(
        &ctx,
        "POST",
        "/api/v2/reading-order-groups:resolveMemberships",
        Some(json!({"thread_ids": []})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(body["errors"][0]["type"], "too_short");
    let (status, _) = call(
        &ctx,
        "POST",
        "/api/v2/reading-order-groups:resolveMemberships",
        Some(json!({"thread_ids": (1..=201).collect::<Vec<i32>>()})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

// ---------------------------------------------------------------------------
// retired test-backdate endpoint / shared TEST_ENVIRONMENT helpers
// ---------------------------------------------------------------------------

static TEST_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct EnvRestore(Option<std::ffi::OsString>);
impl Drop for EnvRestore {
    fn drop(&mut self) {
        if let Some(value) = self.0.take() {
            std::env::set_var("TEST_ENVIRONMENT", value);
        } else {
            std::env::remove_var("TEST_ENVIRONMENT");
        }
    }
}

#[tokio::test]
async fn test_backdate_route_is_retired_without_a_v2_successor() {
    // #5958: the test-only backdate endpoint was retired; no product v2
    // successor exists and no shipped caller uses it. The URL must fall through
    // to the same Rust JSON 404 as every other unregistered legacy path.
    let ctx = setup("lcbackdateretired").await;
    let thread = seed_thread(&ctx, ctx.user_id, "Test", "active", 1, 2).await;
    let (status, body) = call(
        &ctx,
        "PUT",
        &format!("/api/v1/threads/{thread}/test-backdate?days_ago=5"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert_eq!(body["detail"], "Not Found");
}

#[tokio::test]
async fn queue_list_supports_collection_filters_order_by_alias_and_stale_cursor() {
    let ctx = setup("lcqueuefilters").await;
    let (_, _, other_id) = second_user(&ctx).await;

    let active = seed_thread(&ctx, ctx.user_id, "Active One", "active", 1, 1).await;
    let completed = seed_thread(&ctx, ctx.user_id, "Done Saga", "completed", 0, 0).await;
    let excluded = seed_thread(&ctx, ctx.user_id, "Excluded Saga", "excluded", 0, 1).await;
    let stale_old = seed_thread(&ctx, ctx.user_id, "Old Stale", "active", 2, 1).await;
    let stale_older = seed_thread(&ctx, ctx.user_id, "Older Stale", "active", 3, 1).await;
    let fresh = seed_thread(&ctx, ctx.user_id, "Fresh Active", "active", 4, 1).await;
    let _theirs = seed_thread(&ctx, other_id, "Other Excluded", "excluded", 0, 1).await;
    // Canonical eligibility requires real unread issue rows; `issues_remaining`
    // alone does not put a thread in the Option E candidate projection.
    track(&ctx, stale_old, &["unread"]).await;
    track(&ctx, stale_older, &["unread"]).await;

    let pool = ctx.state.pool.get().await.unwrap();
    for (id, days) in [(stale_old, 40_i32), (stale_older, 90_i32)] {
        pool.execute(
            "UPDATE threads SET last_activity_at = NOW() - make_interval(days => $2::int) WHERE id = $1",
            &[&id, &days],
        )
        .await
        .unwrap();
    }
    // The stored block flag is never the stale authority: a row flagged
    // blocked must still be listed while the Option E projection is eligible.
    pool.execute(
        "UPDATE threads SET is_blocked = true WHERE id = $1",
        &[&stale_old],
    )
    .await
    .unwrap();
    pool.execute(
        "UPDATE threads SET last_activity_at = NOW() - interval '1 day' WHERE id = $1",
        &[&fresh],
    )
    .await
    .unwrap();
    drop(pool);

    // completed collection (v2) + order_by alias
    let (status, body) = call(
        &ctx,
        "GET",
        "/api/v2/threads?collection=completed&order_by=title&page_size=50",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let ids: Vec<i64> = body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![completed as i64]);
    assert_eq!(body["next_page_token"], Value::Null);

    // excluded collection (v2) enumerates through queue exclusion semantics endpoint surface
    let (status, body) = call(
        &ctx,
        "GET",
        "/api/v2/threads?collection=excluded&search=Excluded&sort=created&page_size=10",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let ids: Vec<i64> = body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![excluded as i64]);
    assert_eq!(body["threads"][0]["queue_position"], 0);

    // stale collection uses canonical eligibility projection + stable keyset cursor
    let (status, first) = call(
        &ctx,
        "GET",
        "/api/v2/threads?collection=stale&days=30&order_by=created&page_size=1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    assert_eq!(first["filtered_count"], 2);
    let first_ids: Vec<i64> = first["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert_eq!(first_ids, vec![stale_older as i64], "oldest activity first");
    let token = first["next_page_token"].as_str().unwrap().to_string();

    let (status, second) = call(
        &ctx,
        "GET",
        &format!("/api/v2/threads?collection=stale&days=30&order_by=created&page_size=1&page_token={token}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second:?}");
    let second_ids: Vec<i64> = second["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert_eq!(second_ids, vec![stale_old as i64]);
    assert_eq!(second["next_page_token"], Value::Null);

    // active default unchanged
    let (status, body) = call(&ctx, "GET", "/api/v2/threads?search=active", None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let ids: Vec<i64> = body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert!(ids.contains(&(active as i64)));
    assert!(!ids.contains(&(completed as i64)));
}

#[tokio::test]
async fn queue_list_stale_cursor_never_repeats_null_activity_rows() {
    let ctx = setup("lcstalenull").await;
    let null_activity = seed_thread(&ctx, ctx.user_id, "Null Activity", "active", 1, 1).await;
    let older = seed_thread(&ctx, ctx.user_id, "Very Old", "active", 2, 1).await;
    let old = seed_thread(&ctx, ctx.user_id, "Old", "active", 3, 1).await;
    for id in [null_activity, older, old] {
        track(&ctx, id, &["unread"]).await;
    }
    let pool = ctx.state.pool.get().await.unwrap();
    pool.execute(
        "UPDATE threads SET last_activity_at = NULL WHERE id = $1",
        &[&null_activity],
    )
    .await
    .unwrap();
    for (id, days) in [(older, 90_i32), (old, 40_i32)] {
        pool.execute(
            "UPDATE threads SET last_activity_at = NOW() - make_interval(days => $2::int) WHERE id = $1",
            &[&id, &days],
        )
        .await
        .unwrap();
    }
    drop(pool);

    let mut seen = Vec::new();
    let mut token: Option<String> = None;
    let deadline = std::time::Instant::now() + test_support::HANG_GUARD_TIMEOUT;
    loop {
        let path = match token.as_deref() {
            Some(token) => {
                format!("/api/v2/threads?collection=stale&days=30&page_size=1&page_token={token}")
            }
            None => "/api/v2/threads?collection=stale&days=30&page_size=1".to_string(),
        };
        let (status, body) = call(&ctx, "GET", &path, None).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        let ids: Vec<i64> = body["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_i64().unwrap())
            .collect();
        assert!(ids.len() <= 1, "{body:?}");
        seen.extend(ids);
        token = body["next_page_token"].as_str().map(str::to_owned);
        if token.is_none() || std::time::Instant::now() >= deadline {
            break;
        }
    }
    assert_eq!(
        seen,
        vec![null_activity as i64, older as i64, old as i64],
        "NULL activity sorts first and must never reappear after a non-NULL cursor"
    );
}

#[tokio::test]
async fn queue_list_rejects_unbounded_stale_days() {
    let ctx = setup("lcbaddays").await;
    for days in ["0", "3651", "4294967296", "-1"] {
        let (status, body) = call(
            &ctx,
            "GET",
            &format!("/api/v2/threads?collection=stale&days={days}"),
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "days={days}: {body:?}"
        );
    }
}

#[tokio::test]
async fn queue_list_completed_and_excluded_pages_follow_the_bounded_cursor_contract() {
    let ctx = setup("lccollectionpages").await;
    seed_thread(&ctx, ctx.user_id, "Done Alpha", "completed", 0, 0).await;
    seed_thread(&ctx, ctx.user_id, "Done Beta", "completed", 0, 0).await;
    seed_thread(&ctx, ctx.user_id, "Shelf Alpha", "excluded", 0, 1).await;
    seed_thread(&ctx, ctx.user_id, "Shelf Beta", "excluded", 0, 1).await;
    seed_thread(&ctx, ctx.user_id, "Still Active", "active", 1, 1).await;

    for (collection, first_title, second_title) in [
        ("completed", "Done Alpha", "Done Beta"),
        ("excluded", "Shelf Alpha", "Shelf Beta"),
    ] {
        let (status, first) = call(
            &ctx,
            "GET",
            &format!("/api/v2/threads?collection={collection}&sort=title&page_size=1"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{collection}: {first:?}");
        assert_eq!(first["threads"].as_array().unwrap().len(), 1);
        assert_eq!(first["threads"][0]["title"], first_title);
        let token = first["next_page_token"]
            .as_str()
            .unwrap_or_else(|| panic!("{collection} must issue a continuation cursor: {first:?}"));

        let (status, second) = call(
            &ctx,
            "GET",
            &format!(
                "/api/v2/threads?collection={collection}&sort=title&page_size=1&page_token={token}"
            ),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{collection}: {second:?}");
        assert_eq!(second["threads"].as_array().unwrap().len(), 1);
        assert_eq!(second["threads"][0]["title"], second_title);
        assert_eq!(second["next_page_token"], Value::Null);
    }
}
