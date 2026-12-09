#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the Queue issue-level maintenance browse filters
//! on `GET /api/v2/threads` (#6204).
//!
//! A series qualifies when *any* owned issue matches the predicate, including a
//! read issue behind a healthy next-unread issue. The filtered rows, the
//! `filtered_count` total and the per-series maintenance summary all derive
//! from the same statement, the whole-queue `active_count` is unaffected, and
//! an opaque cursor cannot cross filter contexts.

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
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-maintenance-browse-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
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
        .header("x-csrf-token", &ctx.csrf)
        .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
        .body(Body::empty())
        .unwrap();
    let response = router(ctx.state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

async fn seed_thread(ctx: &Ctx, title: &str, queue_position: i32) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status,
                                  manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 0, $3, 'active', '[]'::json, false, false, false,
                     NOW() - make_interval(mins => $3))
             RETURNING id",
            &[&ctx.user_id, &title, &queue_position],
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

async fn set_frontier(ctx: &Ctx, thread_id: i32, next_unread_issue_id: i32) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET next_unread_issue_id = $2, reading_progress = 'in_progress'
             WHERE id = $1",
            &[&thread_id, &next_unread_issue_id],
        )
        .await
        .unwrap();
}

async fn confirm_identity(ctx: &Ctx, issue_id: i32, external_id: &str, cover_url: Option<&str>) {
    let metadata = match cover_url {
        Some(url) => json!({"image": {"original_url": url}}),
        // The provider explicitly reports no usable art: every cover path is empty.
        None => json!({"issue_number": "1", "image": {"original_url": ""}}),
    };
    let identity: i32 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json,
                                              created_at, updated_at)
             VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &metadata],
        )
        .await
        .unwrap()
        .get(0);
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO issue_external_identity_mappings
                (issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
             VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
            &[&issue_id, &identity],
        )
        .await
        .unwrap();
}

fn row<'a>(body: &'a Value, title: &str) -> &'a Value {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["title"] == title)
        .unwrap_or_else(|| panic!("missing thread {title}: {body:?}"))
}

fn titles(body: &Value) -> Vec<String> {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["title"].as_str().unwrap().to_owned())
        .collect()
}

/// Four series: fully unmapped, mapped-but-artless, healthy, and a "healthy
/// next issue with an unmapped read issue behind it".
async fn seed_fixture(ctx: &Ctx) -> (i32, i32, i32, i32) {
    let unmapped = seed_thread(ctx, "Unmapped Series", 1).await;
    let read_unmapped = seed_issue(ctx, unmapped, "1", 1, "read").await;
    let next_unmapped = seed_issue(ctx, unmapped, "2", 2, "unread").await;
    set_frontier(ctx, unmapped, next_unmapped).await;

    let mapped_missing = seed_thread(ctx, "Mapped Missing Art", 2).await;
    let missing_issue = seed_issue(ctx, mapped_missing, "1", 1, "unread").await;
    set_frontier(ctx, mapped_missing, missing_issue).await;
    confirm_identity(ctx, missing_issue, "mapped-missing-art-id", None).await;

    let healthy = seed_thread(ctx, "Healthy Series", 3).await;
    let healthy_issue = seed_issue(ctx, healthy, "1", 1, "unread").await;
    set_frontier(ctx, healthy, healthy_issue).await;
    confirm_identity(
        ctx,
        healthy_issue,
        "healthy-cover-id",
        Some("https://cv.example/healthy.jpg"),
    )
    .await;

    let mixed = seed_thread(ctx, "Mixed Needle", 4).await;
    let read_unmapped_behind = seed_issue(ctx, mixed, "1", 1, "read").await;
    let next_healthy = seed_issue(ctx, mixed, "2", 2, "unread").await;
    set_frontier(ctx, mixed, next_healthy).await;
    confirm_identity(
        ctx,
        next_healthy,
        "mixed-next-cover-id",
        Some("https://cv.example/mixed-next.jpg"),
    )
    .await;

    (read_unmapped, mixed, read_unmapped_behind, next_healthy)
}

#[tokio::test]
async fn unmapped_filter_matches_any_owned_issue_and_keeps_full_active_count() {
    let ctx = setup("browse-unmapped").await;
    let (_read_unmapped, _mixed, read_unmapped_behind, next_healthy) = seed_fixture(&ctx).await;

    let (status, body) = call(&ctx, "/api/v2/threads?browse=unmapped").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(titles(&body), vec!["Unmapped Series", "Mixed Needle"]);
    assert_eq!(body["filtered_count"].as_i64(), Some(2), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(4), "{body:?}");

    let unmapped = row(&body, "Unmapped Series");
    let maintenance = &unmapped["maintenance"];
    assert_eq!(maintenance["unmapped_issue_count"].as_i64(), Some(2));
    assert_eq!(maintenance["mapped_missing_cover_count"].as_i64(), Some(0));
    assert_eq!(maintenance["missing_cover_issue_count"].as_i64(), Some(2));
    assert_eq!(maintenance["affected_issue_count"].as_i64(), Some(2));

    // The previously reported blind spot: a healthy next-unread issue must not
    // hide a read issue that still needs mapping.
    let mixed_row = row(&body, "Mixed Needle");
    assert_eq!(
        mixed_row["series_cover_image_url"].as_str(),
        Some("https://cv.example/mixed-next.jpg")
    );
    assert_eq!(
        mixed_row["maintenance"]["unmapped_issue_count"].as_i64(),
        Some(1)
    );
    assert_eq!(
        mixed_row["maintenance"]["affected_issue_count"].as_i64(),
        Some(1)
    );
    let affected = mixed_row["maintenance"]["affected_issues"]
        .as_array()
        .unwrap();
    assert_eq!(affected.len(), 1);
    assert_eq!(
        affected[0]["issue_id"].as_i64(),
        Some(i64::from(read_unmapped_behind))
    );
    assert_eq!(affected[0]["has_confirmed_identity"].as_bool(), Some(false));
    assert_eq!(affected[0]["status"].as_str(), Some("read"));
    // The next unread issue itself is healthy.
    assert_ne!(
        affected[0]["issue_id"].as_i64(),
        Some(i64::from(next_healthy))
    );
}

#[tokio::test]
async fn missing_cover_filter_distinguishes_mapped_missing_art_from_unmapped() {
    let ctx = setup("browse-missing-cover").await;
    seed_fixture(&ctx).await;

    let (status, body) = call(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        titles(&body),
        vec!["Unmapped Series", "Mapped Missing Art", "Mixed Needle"]
    );
    assert_eq!(body["filtered_count"].as_i64(), Some(3), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(4), "{body:?}");

    let mapped = row(&body, "Mapped Missing Art");
    let maintenance = &mapped["maintenance"];
    assert_eq!(maintenance["unmapped_issue_count"].as_i64(), Some(0));
    assert_eq!(maintenance["mapped_missing_cover_count"].as_i64(), Some(1));
    assert_eq!(maintenance["missing_cover_issue_count"].as_i64(), Some(1));
    assert_eq!(
        maintenance["affected_issues"][0]["has_confirmed_identity"].as_bool(),
        Some(true)
    );
    assert!(maintenance["affected_issues"][0]["cover_image_url"].is_null());

    // A mapped issue with art is not an unmapped one and does not qualify.
    let healthy = row(&body, "Unmapped Series");
    assert_eq!(
        healthy["maintenance"]["unmapped_issue_count"].as_i64(),
        Some(2)
    );
}

#[tokio::test]
async fn cursor_is_bound_to_the_applied_browse_filter() {
    let ctx = setup("browse-cursor").await;
    seed_fixture(&ctx).await;

    let (status, first) = call(&ctx, "/api/v2/threads?browse=unmapped&page_size=1").await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    let token = first["next_page_token"].as_str().expect("cursor token");

    let (status, crossed) = call(
        &ctx,
        &format!("/api/v2/threads?browse=missing_cover&page_size=1&page_token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{crossed:?}");
    assert_eq!(
        crossed["detail"].as_str(),
        Some("Queue page token does not match current search, sort or browse filter")
    );

    // The same token continues the filter it was issued for.
    let (status, next_page) = call(
        &ctx,
        &format!("/api/v2/threads?browse=unmapped&page_size=1&page_token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{next_page:?}");
    assert_eq!(titles(&next_page), vec!["Mixed Needle"]);
    assert_eq!(next_page["filtered_count"].as_i64(), Some(2));
}

#[tokio::test]
async fn each_browse_filter_combines_with_search_and_sort_across_pages() {
    let ctx = setup("browse-combined").await;
    seed_fixture(&ctx).await;

    let cases: [(&str, &str, Vec<&str>); 6] = [
        (
            "unmapped",
            "position",
            vec!["Unmapped Series", "Mixed Needle"],
        ),
        ("unmapped", "title", vec!["Mixed Needle", "Unmapped Series"]),
        (
            "unmapped",
            "created",
            vec!["Unmapped Series", "Mixed Needle"],
        ),
        (
            "missing_cover",
            "position",
            vec!["Unmapped Series", "Mapped Missing Art", "Mixed Needle"],
        ),
        (
            "missing_cover",
            "title",
            vec!["Mapped Missing Art", "Mixed Needle", "Unmapped Series"],
        ),
        (
            "missing_cover",
            "created",
            vec!["Unmapped Series", "Mapped Missing Art", "Mixed Needle"],
        ),
    ];
    for (browse, sort, expected) in cases {
        let mut collected: Vec<String> = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let cursor = token
                .as_deref()
                .map(|value| format!("&page_token={value}"))
                .unwrap_or_default();
            let path =
                format!("/api/v2/threads?browse={browse}&search=i&sort={sort}&page_size=1{cursor}");
            let (status, body) = call(&ctx, &path).await;
            assert_eq!(status, StatusCode::OK, "{sort}/{browse}: {body:?}");
            assert_eq!(
                body["filtered_count"].as_i64(),
                Some(i64::try_from(expected.len()).unwrap())
            );
            collected.extend(titles(&body));
            token = body["next_page_token"].as_str().map(str::to_owned);
            if token.is_none() {
                break;
            }
        }
        assert_eq!(collected, expected, "{sort}/{browse}");
    }
}

#[tokio::test]
async fn unknown_browse_filter_is_rejected_with_the_bounded_vocabulary() {
    let ctx = setup("browse-invalid").await;

    let (status, body) = call(&ctx, "/api/v2/threads?browse=maybe").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(
        body["detail"].as_str(),
        Some("browse must be one of: all, unmapped, missing_cover")
    );
}

#[tokio::test]
async fn mixed_volume_thread_with_all_covers_has_zero_missing_cover_count() {
    // #6346 / #6345: a reader-defined thread may hold issues from several
    // ComicVine volumes. Each confirmed issue keeps its own provider cover, so
    // the thread has nothing left in the missing-cover projection.
    let ctx = setup("mixedvol").await;
    let mixed = seed_thread(&ctx, "Mixed Volume Covers", 1).await;
    let mut issue_ids = Vec::new();
    for number in 1..=5 {
        let issue_id = seed_issue(&ctx, mixed, &number.to_string(), number, "unread").await;
        confirm_identity(
            &ctx,
            issue_id,
            &format!("mixed-volume-{number}"),
            Some(&format!("https://cv.example/mixed-volume-{number}.jpg")),
        )
        .await;
        issue_ids.push(issue_id);
    }
    // Give the thread a frontier, progress and rating the browse read must not
    // rewrite.
    set_frontier(&ctx, mixed, issue_ids[2]).await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET last_rating = 4.5 WHERE id = $1",
            &[&mixed],
        )
        .await
        .unwrap();
    let before = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT title, queue_position, reading_progress, last_rating
             FROM threads WHERE id = $1",
            &[&mixed],
        )
        .await
        .unwrap();
    let before_issues = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, status, position FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&mixed],
        )
        .await
        .unwrap();

    // The missing-cover filter cannot include a fully covered series.
    let (status, missing) = call(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK, "{missing:?}");
    assert!(!titles(&missing)
        .iter()
        .any(|title| title == "Mixed Volume Covers"));

    let (status, all) = call(&ctx, "/api/v2/threads").await;
    assert_eq!(status, StatusCode::OK, "{all:?}");
    let mixed_row = row(&all, "Mixed Volume Covers");
    assert_eq!(
        mixed_row["maintenance"]["missing_cover_issue_count"].as_i64(),
        Some(0)
    );
    assert_eq!(
        mixed_row["maintenance"]["mapped_missing_cover_count"].as_i64(),
        Some(0)
    );
    assert_eq!(
        mixed_row["maintenance"]["unmapped_issue_count"].as_i64(),
        Some(0)
    );
    // The series cover comes from the thread's own next-unread provider art.
    assert_eq!(
        mixed_row["series_cover_image_url"].as_str(),
        Some("https://cv.example/mixed-volume-3.jpg")
    );

    let after = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT title, queue_position, reading_progress, last_rating
             FROM threads WHERE id = $1",
            &[&mixed],
        )
        .await
        .unwrap();
    assert_eq!(after.get::<_, String>(0), before.get::<_, String>(0));
    assert_eq!(after.get::<_, i32>(1), before.get::<_, i32>(1));
    assert_eq!(
        after.get::<_, Option<String>>(2),
        before.get::<_, Option<String>>(2)
    );
    assert_eq!(
        after.get::<_, Option<f64>>(3),
        before.get::<_, Option<f64>>(3)
    );
    let after_issues = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, status, position FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&mixed],
        )
        .await
        .unwrap();
    let read = |rows: &[tokio_postgres::Row]| -> Vec<(i32, String, i32)> {
        rows.iter()
            .map(|row| (row.get(0), row.get(1), row.get(2)))
            .collect()
    };
    assert_eq!(read(&after_issues), read(&before_issues));
}

#[tokio::test]
async fn non_comicvine_confirmed_mapping_is_mapped_but_still_needs_a_cover() {
    // #6346: identity existence comes from the persisted confirmed mapping,
    // not from whether a ComicVine cover row happens to join. A confirmed
    // non-ComicVine identity is therefore never reported as unmapped, while
    // its absent cover still counts in the missing-cover projection.
    let ctx = setup("otherprovider").await;
    let thread_id = seed_thread(&ctx, "Other Provider Mapped", 1).await;
    let issue_id = seed_issue(&ctx, thread_id, "1", 1, "unread").await;
    set_frontier(&ctx, thread_id, issue_id).await;
    let conn = ctx.state.pool.get().await.unwrap();
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json,
                                              created_at, updated_at)
             VALUES ('metron', 'issue', 'metron-1', '{\"issue_number\":\"1\"}'::json, NOW(), NOW())
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
            (issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
         VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, unmapped) = call(&ctx, "/api/v2/threads?browse=unmapped").await;
    assert_eq!(status, StatusCode::OK, "{unmapped:?}");
    assert!(!titles(&unmapped)
        .iter()
        .any(|title| title == "Other Provider Mapped"));

    let (status, missing) = call(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK, "{missing:?}");
    let maintenance = &row(&missing, "Other Provider Mapped")["maintenance"];
    assert_eq!(maintenance["unmapped_issue_count"].as_i64(), Some(0));
    assert_eq!(maintenance["mapped_missing_cover_count"].as_i64(), Some(1));
    assert_eq!(maintenance["missing_cover_issue_count"].as_i64(), Some(1));
    assert_eq!(
        maintenance["affected_issues"][0]["has_confirmed_identity"].as_bool(),
        Some(true)
    );
}

#[tokio::test]
async fn browsing_never_changes_reading_state_or_queue_order() {
    let ctx = setup("browse-readonly").await;
    let (read_unmapped, _mixed, _read_behind, _next_healthy) = seed_fixture(&ctx).await;

    let (status, _) = call(&ctx, "/api/v2/threads?browse=unmapped").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK);

    let stored = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT i.status, t.queue_position
             FROM issues i JOIN threads t ON t.id = i.thread_id WHERE i.id = $1",
            &[&read_unmapped],
        )
        .await
        .unwrap();
    assert_eq!(stored.get::<_, String>(0), "read");
    assert_eq!(stored.get::<_, i32>(1), 1);

    let (status, all) = call(&ctx, "/api/v2/threads").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        titles(&all),
        vec![
            "Unmapped Series",
            "Mapped Missing Art",
            "Healthy Series",
            "Mixed Needle"
        ],
        "browsing must preserve authoritative queue order"
    );
    assert_eq!(all["active_count"].as_i64(), Some(4));
}
