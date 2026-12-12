#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP regressions for canonical stop-reading operations (#6746).
//!
//! Synthetic fixtures mirror the production walkthroughs without touching
//! owner data: an Ultimate-style list where Black Panther #13-24 drop while
//! other titles remain, and an Authority-style strict list abandoned as a
//! whole or from a downstream anchor. Exercises preview/commit/restore
//! against the disposable PostgreSQL schema; hard-fails without
//! `RUST_ROLL_TEST_DATABASE_URL`.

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

static NEXT: AtomicUsize = AtomicUsize::new(1);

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

async fn setup() -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-abandonment-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("abandon-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!("2001:db8::{:x}", NEXT.fetch_add(1, Ordering::Relaxed)),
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
        .filter_map(|c| c.to_str().ok())
        .find_map(|c| c.strip_prefix("csrf_token="))
        .and_then(|c| c.split(';').next())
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

fn authed(method: &str, path: &str, ctx: &Ctx, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
        .header("x-csrf-token", &ctx.csrf)
        .header(header::COOKIE, format!("csrf_token={}", ctx.csrf));
    if let Some(payload) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

async fn insert_thread(ctx: &Ctx, title: &str, position: i32) -> i32 {
    ctx.state.pool.get().await.unwrap().query_one(
        "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at, reading_progress) \
         VALUES ($1, $2, 0, $3, 'active', NOW(), 'not_started') RETURNING id",
        &[&ctx.user_id, &title, &position],
    ).await.unwrap().get(0)
}

async fn insert_issue(ctx: &Ctx, thread_id: i32, number: i32, status: &str) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
         VALUES ($1, $2, $3, $4, NOW()) RETURNING id",
            &[&thread_id, &number.to_string(), &number, &status],
        )
        .await
        .unwrap()
        .get(0)
}

async fn insert_list(ctx: &Ctx, name: &str, mode: &str) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, created_at, updated_at, mode) \
         VALUES ($1, $2, NOW(), NOW(), $3) RETURNING id",
            &[&ctx.user_id, &name, &mode],
        )
        .await
        .unwrap()
        .get(0)
}

async fn insert_entry(ctx: &Ctx, list_id: i32, issue_id: i32, position: i32) {
    ctx.state.pool.get().await.unwrap().execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at, gate, skipped) \
         VALUES ($1, $2, $3, NOW(), 'none', false)",
        &[&list_id, &issue_id, &position],
    ).await.unwrap();
}

async fn sql_one<T>(
    ctx: &Ctx,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> T
where
    T: tokio_postgres::types::FromSqlOwned,
{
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

#[tokio::test(flavor = "multi_thread")]
async fn series_stop_drops_only_black_panther_and_restores_exactly() {
    let ctx = setup().await;
    let bp = insert_thread(&ctx, "Ultimate Black Panther", 2).await;
    let uxm = insert_thread(&ctx, "Ultimate X-Men", 1).await;
    let priest = insert_thread(&ctx, "Black Panther", 3).await;
    let mut bp_read = Vec::new();
    let mut bp_unread = Vec::new();
    for n in 1..=12 {
        bp_read.push(insert_issue(&ctx, bp, n, "read").await);
    }
    for n in 13..=24 {
        bp_unread.push(insert_issue(&ctx, bp, n, "unread").await);
    }
    let uxm13 = insert_issue(&ctx, uxm, 13, "unread").await;
    insert_issue(&ctx, priest, 1, "unread").await;
    ctx.state.pool.get().await.unwrap().execute(
        "UPDATE threads SET issues_remaining = 12, total_issues = 24, reading_progress = 'in_progress' WHERE id = $1",
        &[&bp],
    ).await.unwrap();
    // Confirmed publishing-series identity for the exact BP thread.
    ctx.state.pool.get().await.unwrap().batch_execute(
        "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'series', '4050-156647', '{}'::json, NOW(), NOW())",
    ).await.unwrap();
    let identity_id: i32 = sql_one(
        &ctx,
        "SELECT id FROM external_identities WHERE external_id = '4050-156647'",
        &[],
    )
    .await;
    ctx.state.pool.get().await.unwrap().execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'test', NOW(), NOW())",
        &[&bp, &identity_id],
    ).await.unwrap();
    // BP #13 is an authoritative prerequisite for UXM #13 (reader origin);
    // stopping BP must bypass it, not strand UXM or break snapshot reads.
    ctx.state.pool.get().await.unwrap().execute(
        "INSERT INTO dependencies (source_issue_id, target_issue_id, origin, classification, provenance, created_at) \
         VALUES ($1, $2, 'reader', 'A', 'test', NOW())",
        &[&bp_unread[0], &uxm13],
    ).await.unwrap();
    // Historical rating that must survive untouched.
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO events (type, \"timestamp\", thread_id, issue_id, rating, user_id) \
         VALUES ('rate', NOW(), $1, $2, 4.5, $3)",
            &[&bp, &bp_read[11], &ctx.user_id],
        )
        .await
        .unwrap();
    let list = insert_list(&ctx, "Ultimate Universe", "loose").await;
    insert_entry(&ctx, list, uxm13, 1).await;
    let mut pos = 2;
    for issue in &bp_read {
        insert_entry(&ctx, list, *issue, pos).await;
        pos += 1;
    }
    for issue in &bp_unread[..11] {
        insert_entry(&ctx, list, *issue, pos).await;
        pos += 1;
    }

    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-abandonments/preview",
            &ctx,
            Some(json!({"mode": "series", "thread_id": bp})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    assert_eq!(preview["series_count"], 1);
    assert_eq!(preview["unread_issue_count"], 12, "{preview:?}");
    assert_eq!(preview["nothing_to_stop"], false);
    let hash = preview["scope_hash"].as_str().unwrap().to_owned();

    let (status, committed) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-abandonments",
            &ctx,
            Some(json!({"mode": "series", "thread_id": bp, "scope_hash": hash})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{committed:?}");
    let operation_id = committed["operation_id"].as_i64().expect("operation id") as i32;
    assert_eq!(committed["excluded_thread_ids"], json!([bp]));

    let bp_status: String = sql_one(&ctx, "SELECT status FROM threads WHERE id = $1", &[&bp]).await;
    assert_eq!(bp_status, "excluded");
    let priest_status: String =
        sql_one(&ctx, "SELECT status FROM threads WHERE id = $1", &[&priest]).await;
    assert_eq!(
        priest_status, "active",
        "same-name Priest series must be untouched"
    );
    let exclusion_count: i64 = sql_one(&ctx,
        "SELECT count(*)::bigint FROM collection_exclusions WHERE user_id = $1 AND provider = 'comicvine' AND external_volume_id = '4050-156647'",
        &[&ctx.user_id]).await;
    assert_eq!(exclusion_count, 1);
    let skipped_bp: i64 = sql_one(&ctx,
        "SELECT count(*)::bigint FROM custom_cbl_entries e JOIN issues i ON i.id = e.issue_id WHERE e.list_id = $1 AND i.thread_id = $2 AND e.skipped",
        &[&list, &bp]).await;
    assert_eq!(skipped_bp, 23);
    let skipped_uxm: i64 = sql_one(&ctx,
        "SELECT count(*)::bigint FROM custom_cbl_entries e JOIN issues i ON i.id = e.issue_id WHERE e.list_id = $1 AND i.thread_id = $2 AND e.skipped",
        &[&list, &uxm]).await;
    assert_eq!(skipped_uxm, 0, "other titles remain in order");
    let events: i64 = sql_one(
        &ctx,
        "SELECT count(*)::bigint FROM events WHERE user_id = $1",
        &[&ctx.user_id],
    )
    .await;
    assert_eq!(events, 1, "history preserved");
    let still_unread: i64 = sql_one(
        &ctx,
        "SELECT count(*)::bigint FROM issues WHERE thread_id = $1 AND status = 'unread'",
        &[&bp],
    )
    .await;
    assert_eq!(still_unread, 12, "stop-reading never marks issues read");

    // Snapshot/eligibility reads keep working with BP bypassed (UXM unblocked
    // by the abandoned prerequisite, and no stranded-graph failure).
    let (status, body) = send(
        &ctx.state,
        authed("GET", "/api/v2/threads?page_size=50", &ctx, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // Already-excluded preview is a truthful no-op state.
    let (status, again) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-abandonments/preview",
            &ctx,
            Some(json!({"mode": "series", "thread_id": bp})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again:?}");
    assert_eq!(again["nothing_to_stop"], true);
    let hash2 = again["scope_hash"].as_str().unwrap().to_owned();
    let (status, committed2) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-abandonments",
            &ctx,
            Some(json!({"mode": "series", "thread_id": bp, "scope_hash": hash2})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{committed2:?}");
    assert_eq!(committed2["operation_id"], Value::Null);
    let exclusion_count2: i64 = sql_one(
        &ctx,
        "SELECT count(*)::bigint FROM collection_exclusions WHERE user_id = $1",
        &[&ctx.user_id],
    )
    .await;
    assert_eq!(exclusion_count2, 1, "idempotent: no duplicate exclusions");

    // Grouped restore returns BP and unskips exactly its entries.
    let (status, restored) = send(
        &ctx.state,
        authed(
            "POST",
            &format!("/api/v2/reading-abandonments/{operation_id}/restore"),
            &ctx,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored:?}");
    assert_eq!(restored["restored_thread_ids"], json!([bp]));
    let bp_status: String = sql_one(&ctx, "SELECT status FROM threads WHERE id = $1", &[&bp]).await;
    assert_eq!(bp_status, "active");
    let skipped_bp: i64 = sql_one(&ctx,
        "SELECT count(*)::bigint FROM custom_cbl_entries e JOIN issues i ON i.id = e.issue_id WHERE e.list_id = $1 AND i.thread_id = $2 AND e.skipped",
        &[&list, &bp]).await;
    assert_eq!(skipped_bp, 0);
    let exclusion_count3: i64 = sql_one(
        &ctx,
        "SELECT count(*)::bigint FROM collection_exclusions WHERE user_id = $1",
        &[&ctx.user_id],
    )
    .await;
    assert_eq!(exclusion_count3, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn whole_list_and_branch_protect_shared_series_by_default() {
    let ctx = setup().await;
    let auth = insert_thread(&ctx, "The Authority", 1).await;
    let planetary = insert_thread(&ctx, "Planetary", 2).await;
    let shared = insert_thread(&ctx, "Shared Series", 3).await;
    let a1 = insert_issue(&ctx, auth, 1, "unread").await;
    let a2 = insert_issue(&ctx, auth, 2, "unread").await;
    let a3 = insert_issue(&ctx, auth, 3, "unread").await;
    insert_issue(&ctx, planetary, 1, "read").await;
    let s1 = insert_issue(&ctx, shared, 1, "unread").await;
    insert_issue(&ctx, shared, 2, "unread").await;
    let list = insert_list(&ctx, "Authority", "strict").await;
    let other = insert_list(&ctx, "Elsewhere", "loose").await;
    insert_entry(&ctx, list, a1, 1).await;
    insert_entry(&ctx, list, a2, 2).await;
    insert_entry(&ctx, list, s1, 3).await;
    insert_entry(&ctx, other, s1, 1).await;

    // Branch from the second Authority issue: downstream entries only.
    // Authority is issue-scoped because a1 (before the anchor) remains in
    // the list, and Shared is issue-scoped because it is committed in
    // another list; both series stay queued with only listed issues stopped.
    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-abandonments/preview",
            &ctx,
            Some(json!({"mode": "branch", "list_id": list, "anchor_issue_id": a2})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    assert_eq!(preview["series_count"], 2, "{preview:?}");
    assert_eq!(preview["protected_series_count"], 2, "{preview:?}");
    assert_eq!(
        preview["unread_issue_count"], 2,
        "branch = a2 + shared s1 only: {preview:?}"
    );
    let hash = preview["scope_hash"].as_str().unwrap().to_owned();
    let (status, committed) = send(&ctx.state, authed("POST", "/api/v2/reading-abandonments", &ctx,
        Some(json!({"mode": "branch", "list_id": list, "anchor_issue_id": a2, "scope_hash": hash})))).await;
    assert_eq!(status, StatusCode::OK, "{committed:?}");
    let op = committed["operation_id"].as_i64().unwrap() as i32;
    let auth_status: String =
        sql_one(&ctx, "SELECT status FROM threads WHERE id = $1", &[&auth]).await;
    assert_eq!(
        auth_status, "active",
        "pre-anchor Authority issues keep the series queued"
    );
    let a2_excluded: i64 = sql_one(
        &ctx,
        "SELECT count(*)::bigint FROM collection_exclusions WHERE user_id = $1 AND issue_id = $2",
        &[&ctx.user_id, &a2],
    )
    .await;
    assert_eq!(
        a2_excluded, 1,
        "downstream anchor issue stopped issue-scoped"
    );
    let a1_excluded: i64 = sql_one(
        &ctx,
        "SELECT count(*)::bigint FROM collection_exclusions WHERE user_id = $1 AND issue_id = $2",
        &[&ctx.user_id, &a1],
    )
    .await;
    assert_eq!(a1_excluded, 0, "pre-anchor issue untouched");
    let _ = a3;
    let shared_status: String =
        sql_one(&ctx, "SELECT status FROM threads WHERE id = $1", &[&shared]).await;
    assert_eq!(
        shared_status, "active",
        "protected shared series stays queued"
    );
    let planetary_status: String = sql_one(
        &ctx,
        "SELECT status FROM threads WHERE id = $1",
        &[&planetary],
    )
    .await;
    assert_eq!(planetary_status, "active", "completed series untouched");

    let (status, restored) = send(
        &ctx.state,
        authed(
            "POST",
            &format!("/api/v2/reading-abandonments/{op}/restore"),
            &ctx,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored:?}");
    let auth_status: String =
        sql_one(&ctx, "SELECT status FROM threads WHERE id = $1", &[&auth]).await;
    assert_eq!(auth_status, "active");

    // Whole-list preview counts the full remaining list only.
    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-abandonments/preview",
            &ctx,
            Some(json!({"mode": "whole_list", "list_id": list})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    assert_eq!(preview["series_count"], 2, "{preview:?}");
    assert_eq!(
        preview["unread_issue_count"], 4,
        "a1,a2,a3 + s1: {preview:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_hash_conflicts_without_mutation_and_foreign_thread_is_404() {
    let ctx = setup().await;
    let thread = insert_thread(&ctx, "Stale Series", 1).await;
    let issue = insert_issue(&ctx, thread, 1, "unread").await;
    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-abandonments/preview",
            &ctx,
            Some(json!({"mode": "series", "thread_id": thread})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    let hash = preview["scope_hash"].as_str().unwrap().to_owned();
    // Scope changes after preview: the issue is read elsewhere.
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute("UPDATE issues SET status = 'read' WHERE id = $1", &[&issue])
        .await
        .unwrap();
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-abandonments",
            &ctx,
            Some(json!({"mode": "series", "thread_id": thread, "scope_hash": hash})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let thread_status: String =
        sql_one(&ctx, "SELECT status FROM threads WHERE id = $1", &[&thread]).await;
    assert_eq!(thread_status, "active", "conflict must not mutate");

    let (status, _body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-abandonments/preview",
            &ctx,
            Some(json!({"mode": "series", "thread_id": i32::MAX})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
