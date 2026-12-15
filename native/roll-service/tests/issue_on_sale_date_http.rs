#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6656: reader-entered on-sale dates are persisted per canonical issue,
//! owner-scoped, exact date-only, and independent of ComicVine. Every
//! assertion runs against real PostgreSQL through the mounted router.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

struct Reader {
    token: String,
    csrf: String,
    id: i32,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        % 1_000_000_000
}

async fn setup() -> (Arc<AppState>, Reader, tokio::sync::MutexGuard<'static, ()>) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(
        AppState::new(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("2".into()),
                // Fixture-only budget (cf. #7068): register runs a debug-build
                // bcrypt hash inside the request budget, which can exceed the
                // production timeouts under CI parallel load.
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
                _ => None,
            })
            .unwrap(),
        )
        .unwrap(),
    );
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let reader = register(&state, "on-sale").await;
    (state, reader, guard)
}

async fn register(state: &Arc<AppState>, prefix: &str) -> Reader {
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
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    Reader {
        token: body["access_token"].as_str().unwrap().to_owned(),
        csrf,
        id,
    }
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn call(method: &str, path: &str, reader: &Reader, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf))
        .header(header::CONTENT_TYPE, "application/json");
    match body {
        Some(body) => builder.body(Body::from(body.to_string())).unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn manual_series(state: &Arc<AppState>, reader: &Reader, title: &str) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, created_at) \
             VALUES ($1, 1, 1, 'active', $2, NOW()) RETURNING id",
            &[&title, &reader.id],
        )
        .await
        .unwrap()
        .get(0)
}

async fn put_date(
    state: &Arc<AppState>,
    reader: &Reader,
    issue_id: i64,
    body: Value,
) -> (StatusCode, Value) {
    let path = format!("/api/v2/issues/{issue_id}/onSaleDate");
    send(state, call("PATCH", &path, reader, Some(body))).await
}

async fn issue_detail(state: &Arc<AppState>, reader: &Reader, issue_id: i64) -> Value {
    let path = format!("/api/v2/issues/{issue_id}");
    let (status, body) = send(state, call("GET", &path, reader, None)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

#[tokio::test]
async fn manual_issue_one_date_is_created_corrected_cleared_and_reloaded() {
    let (state, reader, _guard) = setup().await;
    let thread_id = manual_series(&state, &reader, "Absolute Batman: Beyond Ark M").await;
    let (status, created) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &reader,
            Some(json!({"issue_range": "1", "on_sale_date": "2026-12-16"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:?}");
    let issue_id = created["issues"][0]["id"].as_i64().unwrap();
    let before = issue_detail(&state, &reader, issue_id).await;
    assert_eq!(before["on_sale_date"], "2026-12-16");

    let (status, body) = put_date(
        &state,
        &reader,
        issue_id,
        json!({"on_sale_date": "2026-12-23"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body,
        json!({"issue_id": issue_id, "on_sale_date": "2026-12-23"})
    );

    // Independent reload through both read paths.
    let edited = issue_detail(&state, &reader, issue_id).await;
    assert_eq!(edited["on_sale_date"], "2026-12-23");
    for field in ["status", "position", "read_at", "issue_number", "thread_id"] {
        assert_eq!(edited[field], before[field], "{field} must not change");
    }
    let (status, listing) = send(
        &state,
        call(
            "GET",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &reader,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listing:?}");
    assert_eq!(listing["issues"][0]["on_sale_date"], "2026-12-23");

    let (status, body) = put_date(&state, &reader, issue_id, json!({"on_sale_date": null})).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["on_sale_date"], Value::Null);
    assert_eq!(
        issue_detail(&state, &reader, issue_id).await["on_sale_date"],
        Value::Null
    );
}

#[tokio::test]
async fn invalid_partial_missing_and_batch_dates_are_refused_without_writes() {
    let (state, reader, _guard) = setup().await;
    let thread_id = manual_series(&state, &reader, "Date Validation").await;
    let issues_path = format!("/api/v2/threads/{thread_id}/issues");
    let (status, _) = send(
        &state,
        call(
            "POST",
            &issues_path,
            &reader,
            Some(json!({"issue_range": "1-3", "on_sale_date": "2026-12-16"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, created) = send(
        &state,
        call(
            "POST",
            &issues_path,
            &reader,
            Some(json!({"issue_range": "1-2"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created:?}");
    assert_eq!(
        created["total_count"], 2,
        "the refused batch created nothing"
    );
    let issue_id = created["issues"][0]["id"].as_i64().unwrap();
    assert_eq!(
        issue_detail(&state, &reader, issue_id).await["on_sale_date"],
        Value::Null
    );

    put_date(
        &state,
        &reader,
        issue_id,
        json!({"on_sale_date": "2026-12-16"}),
    )
    .await;
    for body in [
        json!({"on_sale_date": "2026-12"}),
        json!({"on_sale_date": "2026-02-30"}),
        json!({"on_sale_date": "2026-12-16T00:00:00Z"}),
        json!({}),
    ] {
        let (status, _) = put_date(&state, &reader, issue_id, body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    assert_eq!(
        issue_detail(&state, &reader, issue_id).await["on_sale_date"],
        "2026-12-16"
    );
}

#[tokio::test]
async fn foreign_readers_and_merged_aliases_cannot_write_a_date() {
    let (state, reader, _guard) = setup().await;
    let other = register(&state, "on-sale-other").await;
    let thread_id = manual_series(&state, &reader, "Owner Scope").await;
    let (_, created) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &reader,
            Some(json!({"issue_range": "1-2"})),
        ),
    )
    .await;
    let canonical = created["issues"][0]["id"].as_i64().unwrap();
    let alias = created["issues"][1]["id"].as_i64().unwrap();

    let (status, _) = put_date(
        &state,
        &other,
        canonical,
        json!({"on_sale_date": "2026-12-16"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        issue_detail(&state, &reader, canonical).await["on_sale_date"],
        Value::Null
    );

    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE issues SET merged_into_issue_id = $1, merged_at = NOW() WHERE id = $2",
        &[&(canonical as i32), &(alias as i32)],
    )
    .await
    .unwrap();
    let (status, _) = put_date(
        &state,
        &reader,
        alias,
        json!({"on_sale_date": "2026-12-16"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let stored: Option<String> = conn
        .query_one(
            "SELECT on_sale_date::text FROM issues WHERE id = $1",
            &[&(alias as i32)],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(stored, None, "an alias never becomes a date authority");
}
