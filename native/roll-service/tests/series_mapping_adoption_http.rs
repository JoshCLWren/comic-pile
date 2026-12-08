#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for series-level ComicVine mapping of an
//! adoption-created series (#6259).
//!
//! CBL adoption names the thread it creates `CBL: <series> (<launch year>)`,
//! and appends ` (run N)` when the same series is adopted twice. The Queue
//! bootstrap plan compared the thread title to the provider volume name with
//! exact normalized equality, so the correct volume was refused with
//! `queue_thread_bootstrap_volume_identity_mismatch` until the reader renamed
//! the series to the exact volume name. Both tests drive the mounted router
//! against the canonical disposable PostgreSQL schema with a synthetic volume
//! roster, and hard-fail without `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

/// The reported production title: the series was created by adopting it from a
/// CBL list, so ComicPile named it, not the reader.
const ADOPTION_TITLE: &str = "CBL: Cosmic Odyssey (1988)";
/// The real ComicVine volume name for that series.
const VOLUME_NAME: &str = "Cosmic Odyssey";
/// A second adoption of the same series keeps the year and adds a run marker.
const ADOPTION_RUN_TITLE: &str = "CBL: Cosmic Odyssey (1988) (run 2)";
const ISSUE_COUNT: i32 = 4;

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup(thread_title: &str) -> Ctx {
    let state = test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("adoption-map-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    seed_adoption_series(&state, user_id, thread_title).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

/// Register through the mounted route so the reader, token and CSRF cookie are
/// the real ones the preview handler validates.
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

/// An owned thread carrying one unread issue per roster entry, exactly as a
/// restored CBL adoption leaves the queue.
async fn seed_adoption_series(state: &Arc<AppState>, user_id: i32, title: &str) -> i32 {
    let connection = state.pool.get().await.unwrap();
    let thread_id: i32 = connection
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 0, 1, 'active', '[]'::json, false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title],
        )
        .await
        .unwrap()
        .get(0);
    for number in 1..=ISSUE_COUNT {
        connection
            .execute(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, $2, $3, 'unread', NOW())",
                &[&thread_id, &number.to_string(), &number],
            )
            .await
            .unwrap();
    }
    thread_id
}

/// The provider volume and its issue roster, the shape `catalog_volume_roster`
/// returns to the plan builder.
fn volume_fixture(external_id: &str, name: &str) -> Value {
    json!({
        "id": external_id,
        "name": name,
        "publisher": {"name": "DC Comics"},
        "start_year": 1988,
        "count_of_issues": ISSUE_COUNT,
        "site_detail_url": format!("https://comicvine.gamespot.com/volume/{external_id}/"),
        "image": null,
    })
}

fn roster_fixture(external_id: &str, first_provider_id: i64) -> Vec<Value> {
    (1..=ISSUE_COUNT)
        .map(|number| {
            json!({
                "issue_id": first_provider_id + i64::from(number) - 1,
                "issue_number": number.to_string(),
                "title": format!("Issue {number}"),
                "thread_id": null,
                "thread_title": null,
                "current_mapping_status": "unresolved",
                "provider": "comicvine",
                "external_id": format!("{external_id}-issue-{number}"),
                "classification": "unresolved",
                "_roster_only": true,
                "_provider_metadata": {
                    "name": format!("Issue {number}"),
                    "issue_number": number.to_string(),
                },
            })
        })
        .collect()
}

/// POST the Queue bootstrap preview exactly as `useQueueSeriesMapping` does.
async fn preview(ctx: &Ctx, external_id: &str, origin_issue_id: i32) -> Value {
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/seriesMappings:preview")
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &ctx.csrf)
                .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
                .body(Body::from(
                    json!({
                        "origin_issue_id": origin_issue_id,
                        "provider": "comicvine",
                        "provider_series_external_id": external_id,
                        "scope_mode": "queue_thread_bootstrap",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn first_issue_id(state: &Arc<AppState>, thread_id: i32) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT id FROM issues WHERE thread_id = $1 ORDER BY position LIMIT 1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0)
}

/// The reported defect: mapping the correct volume to a series named by CBL
/// adoption is refused with an identity mismatch.
#[tokio::test]
async fn adoption_titled_series_maps_to_its_real_comicvine_volume() {
    let ctx = setup(ADOPTION_TITLE).await;
    let thread_id = adoption_thread_id(&ctx).await;
    let origin_issue_id = first_issue_id(&ctx.state, thread_id).await;
    let volume = "4050-6259-cosmic-odyssey";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, VOLUME_NAME),
        roster_fixture(volume, 501_000),
    );

    let body = preview(&ctx, volume, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    assert_eq!(body["scope"]["origin_issue_id"], json!(origin_issue_id));
    assert!(
        body["preview_token"].is_string(),
        "an available scope must issue a token: {body}"
    );
    assert_eq!(
        body["counts"]["safe_exact_match"],
        json!(ISSUE_COUNT),
        "{body}"
    );
    assert_eq!(body["rows"].as_array().map(Vec::len), Some(4), "{body}");
    assert!(
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["thread_id"].as_i64() == Some(i64::from(thread_id))),
        "every owned row stays owned: {body}"
    );
    assert_no_mapping_writes(&ctx).await;
    test_support::clear_test_volume_roster(volume);
}

/// A repeated adoption of the same series carries the extra " (run N)" marker.
#[tokio::test]
async fn repeated_adoption_title_maps_to_its_real_comicvine_volume() {
    let ctx = setup(ADOPTION_RUN_TITLE).await;
    let thread_id = adoption_thread_id(&ctx).await;
    let origin_issue_id = first_issue_id(&ctx.state, thread_id).await;
    let volume = "4050-6259-cosmic-odyssey-run-2";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, VOLUME_NAME),
        roster_fixture(volume, 502_000),
    );

    let body = preview(&ctx, volume, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    test_support::clear_test_volume_roster(volume);
}

/// The identity gate itself must survive: tolerating the adoption prefix must
/// not make any volume acceptable for the series.
#[tokio::test]
async fn unrelated_volume_is_still_refused_for_an_adoption_titled_series() {
    let ctx = setup(ADOPTION_TITLE).await;
    let thread_id = adoption_thread_id(&ctx).await;
    let origin_issue_id = first_issue_id(&ctx.state, thread_id).await;
    let volume = "4050-6259-unrelated";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "An Unrelated Comic"),
        roster_fixture(volume, 503_000),
    );

    let body = preview(&ctx, volume, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "unavailable", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{body}"
    );
    assert!(body["preview_token"].is_null(), "{body}");
    assert_eq!(body["rows"], json!([]), "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(0), "{body}");
    test_support::clear_test_volume_roster(volume);
}

async fn adoption_thread_id(ctx: &Ctx) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM threads WHERE user_id = $1", &[&ctx.user_id])
        .await
        .unwrap()
        .get(0)
}

async fn thread_issue_ids(state: &Arc<AppState>, thread_id: i32) -> Vec<i32> {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

fn row_id(body: &Value, issue_id: i32) -> String {
    body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["issue_id"].as_i64() == Some(i64::from(issue_id)))
        .unwrap_or_else(|| panic!("missing preview row for issue {issue_id}: {body}"))["row_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn commit(ctx: &Ctx, token: &str, key: &str, ids: Vec<String>) -> (StatusCode, Value) {
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/series-mapping-commits")
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &ctx.csrf)
                .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
                .body(Body::from(
                    json!({
                        "preview_token": token,
                        "idempotency_key": key,
                        "approved_row_ids": ids,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn confirmed_external_id(state: &Arc<AppState>, issue_id: i32) -> Option<String> {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_opt(
            "SELECT e.external_id FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.issue_id = $1 AND m.status = 'confirmed'",
            &[&issue_id],
        )
        .await
        .unwrap()
        .map(|row| row.get(0))
}

/// #6343: a changed unapproved row and a conflicting confirmed mapping must not
/// discard the still-valid approved rows. The conflicting row is refused before
/// any write and its existing mapping is never replaced.
#[tokio::test]
async fn approved_rows_commit_past_an_unapproved_change_and_keep_conflicts_intact() {
    let ctx = setup(ADOPTION_TITLE).await;
    let thread_id = adoption_thread_id(&ctx).await;
    let issue_ids = thread_issue_ids(&ctx.state, thread_id).await;
    let volume = "4050-6343-adoption-commit";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, VOLUME_NAME),
        roster_fixture(volume, 504_000),
    );
    let body = preview(&ctx, volume, issue_ids[0]).await;
    let token = body["preview_token"].as_str().unwrap();
    let first = row_id(&body, issue_ids[0]);
    let second = row_id(&body, issue_ids[1]);

    // A concurrent writer confirmed issue #1 to a different identity, and an
    // unapproved issue changed its label between preview and commit.
    let connection = ctx.state.pool.get().await.unwrap();
    let conflicting_identity: i32 = connection
        .query_one(
            "INSERT INTO external_identities
               (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', 'adoption-conflict-identity', '{}'::json, NOW(), NOW())
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    connection
        .execute(
            "INSERT INTO issue_external_identity_mappings
               (issue_id, external_identity_id, status, evidence_source, confidence,
                created_at, updated_at, evidence_json)
             VALUES ($1, $2, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json)",
            &[&issue_ids[0], &conflicting_identity],
        )
        .await
        .unwrap();
    connection
        .execute(
            "UPDATE issues SET issue_number = '99' WHERE id = $1",
            &[&issue_ids[2]],
        )
        .await
        .unwrap();
    drop(connection);

    let (status, committed) =
        commit(&ctx, token, "adoption-commit-key", vec![first.clone(), second]).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    assert_eq!(
        committed["confirmed_issue_ids"],
        json!([issue_ids[1]]),
        "{committed}"
    );
    let refused = committed["refused_rows"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{committed}");
    assert_eq!(refused[0]["row_id"], first);
    assert_eq!(refused[0]["reason_code"], "confirmed_mapping_conflict");
    assert_eq!(
        confirmed_external_id(&ctx.state, issue_ids[0]).await.as_deref(),
        Some("adoption-conflict-identity"),
        "the existing confirmed mapping is never erased"
    );
    assert_eq!(
        confirmed_external_id(&ctx.state, issue_ids[1])
            .await
            .as_deref(),
        Some(format!("{volume}-issue-2").as_str())
    );
    assert_eq!(confirmed_external_id(&ctx.state, issue_ids[2]).await, None);
    test_support::clear_test_volume_roster(volume);
}

/// A preview is read-only: approving a scope never happens here, and nothing
/// may be written on the reader's behalf.
async fn assert_no_mapping_writes(ctx: &Ctx) {
    let connection = ctx.state.pool.get().await.unwrap();
    for (sql, label) in [
        (
            "SELECT count(*) FROM thread_external_series_mappings",
            "series mappings",
        ),
        (
            "SELECT count(*) FROM issue_external_identity_mappings",
            "issue mappings",
        ),
        ("SELECT count(*) FROM external_identities", "identities"),
        (
            "SELECT count(*) FROM catalog_commit_receipts",
            "commit receipts",
        ),
    ] {
        let count: i64 = connection.query_one(sql, &[]).await.unwrap().get(0);
        assert_eq!(count, 0, "{label} must stay empty after a preview");
    }
}
