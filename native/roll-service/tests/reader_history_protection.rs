#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Durable reader-history protection across real mutation paths (#6743).
//!
//! The canonical disposable PostgreSQL schema is built from every migration.
//! These regressions prove that normal application mutations still update
//! current state while the append-only journal keeps the exact prior issue
//! association, rating and identity, and that the journal itself cannot be
//! rewritten without the documented maintenance boundary.
//!
//! Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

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
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-reader-history-secret".into()),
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
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn authed(method: &str, path: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    match body {
        Some(payload) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

struct SeededSeries {
    thread_id: i32,
    read_issue_ids: Vec<i32>,
    rating_event_ids: Vec<i32>,
}

/// A Black Panther-style synthetic series: 24 issues, 12 read with ratings and
/// 12 unread, plus one read and one rating event for every read issue.
async fn seed_series(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    title: &str,
) -> SeededSeries {
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
                 user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ($1, 'comic', 12, 1, 'active', $2, NOW() - interval '60 days', 24, \
                 'in_progress', false) RETURNING id",
            &[&title, &user_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issues (thread_id, issue_number, status, read_at, created_at, position) \
         SELECT $1, n::text, \
                CASE WHEN n <= 12 THEN 'read' ELSE 'unread' END, \
                CASE WHEN n <= 12 THEN NOW() - interval '30 days' + n * interval '1 day' END, \
                NOW() - interval '60 days' + n * interval '1 day', n \
         FROM generate_series(1, 24) n",
        &[&thread_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, issues_read) \
         SELECT 'read', i.read_at, $2, i.thread_id, i.id, i.issue_number, 1 \
         FROM issues i WHERE i.thread_id = $1 AND i.status = 'read'",
        &[&thread_id, &user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, rating) \
         SELECT 'rate', i.read_at + interval '1 minute', $2, i.thread_id, i.id, \
                i.issue_number, 4.0 + (i.position % 5) \
         FROM issues i WHERE i.thread_id = $1 AND i.status = 'read'",
        &[&thread_id, &user_id],
    )
    .await
    .unwrap();
    let read_issue_ids: Vec<i32> = conn
        .query(
            "SELECT id FROM issues WHERE thread_id = $1 AND status = 'read' ORDER BY id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    let rating_event_ids: Vec<i32> = conn
        .query(
            "SELECT id FROM events WHERE thread_id = $1 AND type = 'rate' ORDER BY id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    SeededSeries {
        thread_id,
        read_issue_ids,
        rating_event_ids,
    }
}

#[tokio::test]
async fn thread_removal_archives_exact_events_issues_and_thread() {
    let ctx = setup("hist-thread").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Ultimate Black Panther").await;
    let archived_before: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_records", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(archived_before, 0, "no history is archived before a mutation");
    drop(conn);

    let (status, body) = send(
        &ctx.state,
        authed(
            "DELETE",
            &format!("/api/v2/threads/{}", seeded.thread_id),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body:?}");

    let conn = ctx.state.pool.get().await.unwrap();
    let current_events: i64 = conn
        .query_one(
            "SELECT count(*) FROM events WHERE thread_id = $1",
            &[&seeded.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(current_events, 0, "the removal still clears live rows");

    let archived_events: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_events \
             WHERE thread_id = $1 AND reason = 'event_deleted'",
            &[&seeded.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(archived_events, 24, "every read and rating event is retained");

    let archived_ratings: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_events \
             WHERE thread_id = $1 AND event_type = 'rate' AND rating IS NOT NULL",
            &[&seeded.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(archived_ratings, 12, "every original rating is retained");

    let archived_issue_ids: Vec<i32> = conn
        .query(
            "SELECT DISTINCT issue_id FROM reader_history_events \
             WHERE thread_id = $1 AND event_type = 'rate' ORDER BY issue_id",
            &[&seeded.thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        archived_issue_ids, seeded.read_issue_ids,
        "the exact issue association survives the cascade"
    );

    let (archived_read, archived_unread): (i64, i64) = {
        let row = conn
            .query_one(
                "SELECT count(*) FILTER (WHERE row_data->>'status' = 'read'), \
                        count(*) FILTER (WHERE row_data->>'status' = 'unread') \
                 FROM reader_history_records \
                 WHERE source_table = 'issues' AND thread_id = $1",
                &[&seeded.thread_id],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(
        (archived_read, archived_unread),
        (12, 12),
        "mixed read/unread identity is retained exactly"
    );

    let archived_title: String = conn
        .query_one(
            "SELECT row_data->>'title' FROM reader_history_records \
             WHERE source_table = 'threads' AND source_id = $1::bigint",
            &[&seeded.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(archived_title, "Ultimate Black Panther");
}

#[tokio::test]
async fn direct_event_rewrite_and_delete_keep_the_original_fact() {
    let ctx = setup("hist-direct").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Direct Mutation").await;
    let event_id = seeded.rating_event_ids[0];
    let original: (i32, f64) = {
        let row = conn
            .query_one(
                "SELECT issue_id, rating FROM events WHERE id = $1",
                &[&event_id],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };

    // Simulate the SET NULL detached by an issue delete, directly at the DB.
    conn.execute(
        "UPDATE events SET issue_id = NULL, rating = NULL WHERE id = $1",
        &[&event_id],
    )
    .await
    .unwrap();
    let archived: (Option<i32>, Option<f64>, String) = {
        let row = conn
            .query_one(
                "SELECT issue_id, rating, reason FROM reader_history_records \
                 WHERE source_table = 'events' AND source_id = $1::bigint ORDER BY id DESC LIMIT 1",
                &[&event_id],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1), row.get(2))
    };
    assert_eq!(archived.0, Some(original.0));
    assert_eq!(archived.1, Some(original.1));
    assert_eq!(archived.2, "event_issue_reassociated");

    conn.execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();
    let retained: i64 = conn
        .query_one(
            "SELECT count(*) FROM reader_history_records \
             WHERE source_table = 'events' AND source_id = $1::bigint",
            &[&event_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(retained, 2, "the rewrite and the delete are both auditable");
}

#[tokio::test]
async fn read_and_rating_corrections_append_without_erasing_originals() {
    let ctx = setup("hist-correction").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Corrections").await;
    let issue_id = seeded.read_issue_ids[0];
    drop(conn);

    let (status, body) = send(
        &ctx.state,
        authed(
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "status": "unread",
                "idempotency_key": "history-correction-unread",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let conn = ctx.state.pool.get().await.unwrap();
    let original_rating_events: i64 = conn
        .query_one(
            "SELECT count(*) FROM events WHERE issue_id = $1 AND type = 'rate' AND rating IS NOT NULL",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        original_rating_events, 1,
        "the original rating event is not rewritten"
    );
    let correction_events: i64 = conn
        .query_one(
            "SELECT count(*) FROM events \
             WHERE issue_id = $1 AND type = 'issue_unread'",
            &[&issue_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(correction_events, 1, "a compensating event is appended");
    let status_now: String = conn
        .query_one("SELECT status FROM issues WHERE id = $1", &[&issue_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(status_now, "unread", "the current projection is correct");
}

#[tokio::test]
async fn archive_rejects_rewrite_until_the_maintenance_boundary() {
    let ctx = setup("hist-maintenance").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Maintenance").await;
    conn.execute(
        "DELETE FROM events WHERE id = ANY($1::int[])",
        &[&seeded.rating_event_ids],
    )
    .await
    .unwrap();

    let error = conn
        .execute(
            "UPDATE reader_history_records SET reason = 'tampered'",
            &[],
        )
        .await
        .unwrap_err();
    assert_eq!(
        error.as_db_error().unwrap().code(),
        &tokio_postgres::error::SqlState::from_code("23001"),
        "the journal is append-only"
    );

    conn.batch_execute(
        "BEGIN; \
         SET LOCAL comic_pile.reader_history_maintenance = 'on'; \
         UPDATE reader_history_records SET reason = reason WHERE source_table = 'events'; \
         COMMIT;",
    )
    .await
    .expect("the documented owner maintenance boundary permits retention work");
}

#[tokio::test]
async fn queue_exclusion_and_restore_leave_past_records_untouched() {
    let ctx = setup("hist-queue").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let seeded = seed_series(&conn, ctx.user_id, "Queue Only").await;
    let before: (i64, i64) = {
        let row = conn
            .query_one(
                "SELECT (SELECT count(*) FROM events WHERE thread_id = $1), \
                        (SELECT count(*) FROM reader_history_records WHERE thread_id = $1)",
                &[&seeded.thread_id],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    drop(conn);

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [seeded.thread_id]})),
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
            Some(json!({"thread_ids": [seeded.thread_id]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let conn = ctx.state.pool.get().await.unwrap();
    let after: (i64, i64) = {
        let row = conn
            .query_one(
                "SELECT (SELECT count(*) FROM events WHERE thread_id = $1), \
                        (SELECT count(*) FROM reader_history_records WHERE thread_id = $1)",
                &[&seeded.thread_id],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(after, before, "queue exclusion/restore only changes the future");
}
