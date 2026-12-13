#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed regression for the Upcoming Releases Queue browse filter (#6659).
//!
//! Upcoming is the canonical reading projection's future on-sale set: an
//! unread, non-excluded, non-alias issue whose exact date is later than the
//! documented America/Chicago release day. It includes issues after an already
//! released frontier, never renumbers queue positions, and disappears on the
//! next read once the release day arrives.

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
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-upcoming-queue-secret".into()),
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
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .header("x-csrf-token", &ctx.csrf)
                .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

async fn seed_thread(ctx: &Ctx, title: &str, queue_position: i32, total_issues: i32) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, total_issues,
                                  queue_position, status, manual_creator_credits,
                                  is_test, is_blocked, queue_position_is_manual,
                                  created_at)
             VALUES ($1, $2, $3, $3, $4, 'active', '[]'::json, false, false, false,
                     NOW() - make_interval(mins => $4))
             RETURNING id",
            &[&ctx.user_id, &title, &total_issues, &queue_position],
        )
        .await
        .unwrap()
        .get(0)
}

/// Insert one issue; `on_sale_offset` is a day offset from the documented
/// Chicago release day (negative = already on sale, positive = upcoming).
async fn seed_issue(
    ctx: &Ctx,
    thread_id: i32,
    number: &str,
    position: i32,
    status: &str,
    on_sale_offset: Option<i32>,
) -> i32 {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at, on_sale_date)
             VALUES ($1, $2, $3, $4, NOW(),
                     CASE WHEN $5::int IS NULL THEN NULL
                          ELSE (now() AT TIME ZONE 'America/Chicago')::date + $5::int END)
             RETURNING id",
            &[&thread_id, &number, &status, &position, &on_sale_offset],
        )
        .await
        .unwrap()
        .get(0)
}

async fn set_frontier(ctx: &Ctx, thread_id: i32, issue_id: i32) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET next_unread_issue_id = $2, reading_progress = 'in_progress'
             WHERE id = $1",
            &[&thread_id, &issue_id],
        )
        .await
        .unwrap();
}

async fn merge_alias(ctx: &Ctx, alias_id: i32, canonical_id: i32) {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE issues SET merged_into_issue_id = $2 WHERE id = $1",
            &[&alias_id, &canonical_id],
        )
        .await
        .unwrap();
}

fn titles(body: &Value) -> Vec<String> {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["title"].as_str().unwrap().to_owned())
        .collect()
}

fn row<'a>(body: &'a Value, title: &str) -> &'a Value {
    body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["title"] == title)
        .unwrap_or_else(|| panic!("missing thread {title}: {body:?}"))
}

struct Fixture {
    absolute: i32,
    absolute_issue: i32,
    frontier_issue: i32,
    later_issues: Vec<i32>,
}

async fn seed_fixture(ctx: &Ctx) -> Fixture {
    let absolute = seed_thread(ctx, "Absolute Batman: Beyond Ark M", 1, 1).await;
    let absolute_issue = seed_issue(ctx, absolute, "1", 1, "unread", Some(1)).await;
    set_frontier(ctx, absolute, absolute_issue).await;

    let frontier = seed_thread(ctx, "Frontier Released", 2, 4).await;
    let frontier_issue = seed_issue(ctx, frontier, "1", 1, "unread", None).await;
    let later_two = seed_issue(ctx, frontier, "2", 2, "unread", Some(2)).await;
    let later_three = seed_issue(ctx, frontier, "3", 3, "unread", Some(3)).await;
    let alias = seed_issue(ctx, frontier, "4", 4, "unread", Some(2)).await;
    merge_alias(ctx, alias, later_two).await;
    set_frontier(ctx, frontier, frontier_issue).await;

    // A read issue with a future date is history, not an upcoming release.
    let read_future = seed_thread(ctx, "Only Read Future", 3, 1).await;
    let read_issue = seed_issue(ctx, read_future, "1", 1, "read", Some(4)).await;
    set_frontier(ctx, read_future, read_issue).await;

    // Already released: never upcoming even though it is unread.
    let released = seed_thread(ctx, "Released Already", 4, 1).await;
    let released_issue = seed_issue(ctx, released, "1", 1, "unread", Some(-1)).await;
    set_frontier(ctx, released, released_issue).await;

    Fixture {
        absolute,
        absolute_issue,
        frontier_issue,
        later_issues: vec![later_two, later_three],
    }
}

#[tokio::test]
async fn upcoming_filter_shows_future_unread_issues_beyond_the_frontier() {
    let ctx = setup("upcoming-queue").await;
    let fixture = seed_fixture(&ctx).await;

    let (status, body) = call(&ctx, "/api/v2/threads?browse=upcoming").await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    // Blocked rows stay grouped last, exactly like the normal Queue; the
    // filter never invents a different order.
    assert_eq!(
        titles(&body),
        vec!["Frontier Released", "Absolute Batman: Beyond Ark M"]
    );
    assert_eq!(body["filtered_count"].as_i64(), Some(2), "{body:?}");
    assert_eq!(body["active_count"].as_i64(), Some(4), "{body:?}");

    let absolute = row(&body, "Absolute Batman: Beyond Ark M");
    assert_eq!(absolute["id"].as_i64(), Some(i64::from(fixture.absolute)));
    assert_eq!(absolute["is_blocked"].as_bool(), Some(true));
    let reason = absolute["blocking_reasons"][0]
        .as_str()
        .unwrap_or_else(|| panic!("missing release reason: {absolute}"));
    assert!(reason.starts_with("Not released until "), "{reason}");
    let absolute_upcoming = &absolute["upcoming"];
    assert_eq!(absolute_upcoming["issue_count"].as_i64(), Some(1));
    assert_eq!(
        absolute_upcoming["issues"][0]["issue_id"].as_i64(),
        Some(i64::from(fixture.absolute_issue))
    );
    assert_eq!(
        absolute_upcoming["issues"][0]["issue_number"].as_str(),
        Some("1")
    );
    assert_eq!(
        absolute_upcoming["issue_limit_reached"].as_bool(),
        Some(false)
    );
    // Mapping state is a separate projection from the release date.
    assert_eq!(
        absolute["comicvine_mapping"]["needs_mapping_count"].as_i64(),
        Some(1)
    );

    let frontier = row(&body, "Frontier Released");
    // The released #1 stays the frontier and the series stays rollable; the
    // future issues are only listed as upcoming.
    assert_eq!(frontier["is_blocked"].as_bool(), Some(false));
    assert_eq!(frontier["next_unread_issue_number"].as_str(), Some("1"));
    assert_eq!(frontier["upcoming"]["issue_count"].as_i64(), Some(2));
    let upcoming_ids: Vec<i64> = frontier["upcoming"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect();
    assert_eq!(
        upcoming_ids,
        fixture
            .later_issues
            .iter()
            .map(|id| i64::from(*id))
            .collect::<Vec<_>>()
    );

    // The normal Queue keeps every row and its authoritative order, and the
    // filter read never marks anything read or moves a queue position.
    let (status, all) = call(&ctx, "/api/v2/threads").await;
    assert_eq!(status, StatusCode::OK, "{all:?}");
    assert_eq!(
        titles(&all),
        vec![
            "Frontier Released",
            "Released Already",
            "Absolute Batman: Beyond Ark M",
            "Only Read Future"
        ]
    );
    assert_eq!(
        row(&all, "Absolute Batman: Beyond Ark M")["stored_position"].as_i64(),
        Some(1)
    );
    let stored = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT i.status, t.queue_position
             FROM issues i JOIN threads t ON t.id = i.thread_id WHERE i.id = $1",
            &[&fixture.frontier_issue],
        )
        .await
        .unwrap();
    assert_eq!(stored.get::<_, String>(0), "unread");
    assert_eq!(stored.get::<_, i32>(1), 2);
}

#[tokio::test]
async fn upcoming_badge_and_filter_clear_on_the_next_read_after_release_day() {
    let ctx = setup("upcoming-boundary").await;
    let fixture = seed_fixture(&ctx).await;

    {
        let conn = ctx.state.pool.get().await.unwrap();
        for row in conn
            .query(
                "SELECT id, thread_id, issue_number, status, on_sale_date::text, merged_into_issue_id
                 FROM issues ORDER BY id",
                &[],
            )
            .await
            .unwrap()
        {
            eprintln!(
                "DEBUG issue {:?} {:?} {:?} {:?} {:?} {:?}",
                row.get::<_, i32>(0),
                row.get::<_, i32>(1),
                row.get::<_, String>(2),
                row.get::<_, String>(3),
                row.get::<_, Option<String>>(4),
                row.get::<_, Option<i32>>(5)
            );
        }
        let as_of: String = conn
            .query_one(
                "SELECT to_char((now() AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD')",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        eprintln!("DEBUG as_of {as_of}");
        for row in conn
            .query(
                "SELECT id, title, status, queue_position, user_id FROM threads ORDER BY id",
                &[],
            )
            .await
            .unwrap()
        {
            eprintln!(
                "DEBUG thread {:?} {:?} {:?} {:?} {:?}",
                row.get::<_, i32>(0),
                row.get::<_, String>(1),
                row.get::<_, String>(2),
                row.get::<_, i32>(3),
                row.get::<_, i32>(4)
            );
        }
    }
    let (status, before) = call(&ctx, "/api/v2/threads?browse=upcoming").await;
    eprintln!("DEBUG test before titles={:?}", titles(&before));
    assert_eq!(status, StatusCode::OK, "{before:?}");
    assert_eq!(
        row(&before, "Absolute Batman: Beyond Ark M")["upcoming"]["issue_count"].as_i64(),
        Some(1)
    );

    // Release day: the same stored date is no longer in the future. No sync or
    // mutation of the issue is needed, only the next normal Queue read.
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE issues SET on_sale_date = (now() AT TIME ZONE 'America/Chicago')::date
             WHERE id = $1",
            &[&fixture.absolute_issue],
        )
        .await
        .unwrap();

    let (status, after) = call(&ctx, "/api/v2/threads?browse=upcoming").await;
    assert_eq!(status, StatusCode::OK, "{after:?}");
    assert_eq!(titles(&after), vec!["Frontier Released"]);
    assert_eq!(after["filtered_count"].as_i64(), Some(1));

    let (status, all) = call(&ctx, "/api/v2/threads").await;
    assert_eq!(status, StatusCode::OK, "{all:?}");
    let absolute = row(&all, "Absolute Batman: Beyond Ark M");
    assert!(
        absolute.get("upcoming").is_none(),
        "no stale upcoming badge: {absolute}"
    );
    // The released issue is now an ordinary available frontier.
    assert_eq!(absolute["is_blocked"].as_bool(), Some(false));
}

#[tokio::test]
async fn upcoming_is_bounded_to_the_canonical_browse_vocabulary() {
    let ctx = setup("upcoming-vocabulary").await;
    let (status, body) = call(&ctx, "/api/v2/threads?browse=maybe").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(
        body["detail"].as_str(),
        Some("browse must be one of: all, unmapped, missing_cover, upcoming")
    );
}
