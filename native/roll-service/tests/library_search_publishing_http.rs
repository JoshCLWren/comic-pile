#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for #6690: the bounded library search
//! exposes only verified publishing display, projected from persisted
//! ComicVine issue cover dates and the series volume matching the confirmed
//! issue's exact provider volume id. No provider socket is opened and every
//! fixture is synthetic. Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use tokio_postgres::Client;
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

type Session = (
    Arc<AppState>,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

async fn setup_user(prefix: &str) -> Session {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("3".into()),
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
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_owned();
    let conn = state.pool.get().await.unwrap();
    let owner: i32 = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (state, token, owner, guard)
}

async fn stranger(conn: &Client, prefix: &str) -> i32 {
    conn.query_one(
        "INSERT INTO users (username, email, password_hash) VALUES ($1, $2, 'hash') RETURNING id",
        &[
            &format!("{prefix}-stranger-{}", unique_suffix()),
            &format!("{prefix}-{}@example.com", unique_suffix()),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

async fn get(state: &Arc<AppState>, token: &str, path: &str) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes).to_string() })),
    )
}

async fn thread(conn: &Client, owner: i32, title: &str, queue_position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues, reading_progress)
         VALUES ($1, $2, 'Comic', 3, $3, 'active', now(), 3, '0%') RETURNING id",
        &[&owner, &title, &queue_position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Client, thread_id: i32, number: &str, status: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
         VALUES ($1, $2, $3, now(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue_identity(conn: &Client, external_id: &str, metadata: Value) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES ('comicvine', 'issue', $1, $2, now(), now()) RETURNING id",
        &[&external_id, &metadata],
    )
    .await
    .unwrap()
    .get(0)
}

async fn series_identity(conn: &Client, external_id: &str, metadata: Value) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES ('comicvine', 'series', $1, $2, now(), now()) RETURNING id",
        &[&external_id, &metadata],
    )
    .await
    .unwrap()
    .get(0)
}

async fn mapping(conn: &Client, issue_id: i32, identity_id: i32, status: &str) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
            (issue_id, external_identity_id, status, confidence, evidence_json, created_at, updated_at)
         VALUES ($1, $2, $3, 0.9, '{}'::json, now(), now())",
        &[&issue_id, &identity_id, &status],
    )
    .await
    .unwrap();
}

async fn thread_series_mapping(conn: &Client, thread_id: i32, identity_id: i32, status: &str) {
    conn.execute(
        "INSERT INTO thread_external_series_mappings
            (thread_id, external_identity_id, status, created_at, updated_at)
         VALUES ($1, $2, $3, now(), now())",
        &[&thread_id, &identity_id, &status],
    )
    .await
    .unwrap();
}

async fn all_items(state: &Arc<AppState>, token: &str) -> Vec<Value> {
    let mut items = Vec::new();
    let mut page_token: Option<String> = None;
    for _ in 0..20 {
        let mut path = "/api/v2/library/issueMatches?scope=library&limit=3".to_owned();
        if let Some(ref token) = page_token {
            path.push_str(&format!("&page_token={token}"));
        }
        let (status, body) = get(state, token, &path).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        let page = body["items"].as_array().unwrap();
        assert!(page.len() <= 3);
        items.extend(page.iter().cloned());
        page_token = body["next_page_token"].as_str().map(str::to_owned);
        if page_token.is_none() {
            return items;
        }
    }
    panic!("pagination did not terminate");
}

#[tokio::test]
async fn search_projects_only_verified_publisher_and_cover_year_per_issue() {
    let (state, token, owner, _guard) = setup_user("publishing").await;
    let conn = state.pool.get().await.unwrap();
    let stranger_id = stranger(&conn, "publishing").await;

    let thread_id = thread(&conn, owner, "Mixed Volume Series", 1).await;
    // A thread-level series mapping is never the source of publisher display,
    // even when it is confirmed: only the issue's own volume can match.
    let unrelated = series_identity(&conn, "999", json!({"publisher": "Wrong Publisher"})).await;
    thread_series_mapping(&conn, thread_id, unrelated, "confirmed").await;
    let candidate_thread =
        series_identity(&conn, "888", json!({"publisher": "Thread Candidate"})).await;
    thread_series_mapping(&conn, thread_id, candidate_thread, "candidate").await;

    // 1: exact volume with object publisher and a full cover date.
    let exact = issue(&conn, thread_id, "1", "unread", 1).await;
    let exact_identity = issue_identity(
        &conn,
        "cv-issue-exact",
        json!({"volume": {"id": "111"}, "cover_date": "1988-03-01"}),
    )
    .await;
    mapping(&conn, exact, exact_identity, "confirmed").await;
    series_identity(&conn, "111", json!({"publisher": {"name": "DC Comics"}})).await;

    // 2: same thread, different volume: each issue resolves its own publisher.
    let mixed = issue(&conn, thread_id, "2", "unread", 2).await;
    let mixed_identity = issue_identity(
        &conn,
        "cv-issue-mixed",
        json!({"volume": {"id": "222"}, "cover_date": "2004-07-15"}),
    )
    .await;
    mapping(&conn, mixed, mixed_identity, "confirmed").await;
    series_identity(&conn, "222", json!({"publisher": "Image Comics"})).await;

    // 3: known publisher, malformed cover date.
    let bad_date = issue(&conn, thread_id, "3", "unread", 3).await;
    let bad_date_identity = issue_identity(
        &conn,
        "cv-issue-bad-date",
        json!({"volume_id": "333", "cover_date": "not-a-date"}),
    )
    .await;
    mapping(&conn, bad_date, bad_date_identity, "confirmed").await;
    series_identity(&conn, "333", json!({"publisher": "Marvel"})).await;

    // 4: confirmed cover year with no volume publisher evidence at all.
    let no_publisher = issue(&conn, thread_id, "4", "unread", 4).await;
    let no_publisher_identity = issue_identity(
        &conn,
        "cv-issue-no-publisher",
        json!({"volume": {"id": "444"}, "cover_date": "1999-12-31"}),
    )
    .await;
    mapping(&conn, no_publisher, no_publisher_identity, "confirmed").await;

    // 5: contradictory volume keys never pick one; the year is independent.
    let contradictory = issue(&conn, thread_id, "5", "unread", 5).await;
    let contradictory_identity = issue_identity(
        &conn,
        "cv-issue-contradictory",
        json!({"volume_id": "555", "volume": {"id": "556"}, "cover_date": "2001-02-03"}),
    )
    .await;
    mapping(&conn, contradictory, contradictory_identity, "confirmed").await;
    series_identity(&conn, "555", json!({"publisher": "Contradiction A"})).await;
    series_identity(&conn, "556", json!({"publisher": "Contradiction B"})).await;

    // 6: empty publisher and empty cover date return null independently.
    let empty = issue(&conn, thread_id, "6", "unread", 6).await;
    let empty_identity = issue_identity(
        &conn,
        "cv-issue-empty",
        json!({"volume": {"id": "666"}, "cover_date": ""}),
    )
    .await;
    mapping(&conn, empty, empty_identity, "confirmed").await;
    series_identity(&conn, "666", json!({"publisher": "  "})).await;

    // 7: a candidate issue mapping contributes nothing, even with a series row.
    let candidate = issue(&conn, thread_id, "7", "unread", 7).await;
    let candidate_identity = issue_identity(
        &conn,
        "cv-issue-candidate",
        json!({"volume": {"id": "777"}, "cover_date": "2010-01-01"}),
    )
    .await;
    mapping(&conn, candidate, candidate_identity, "candidate").await;
    series_identity(&conn, "777", json!({"publisher": "Issue Candidate"})).await;

    // 8: impossible calendar dates are malformed evidence, not a cover year.
    let impossible_date = issue(&conn, thread_id, "8", "unread", 8).await;
    let impossible_date_identity = issue_identity(
        &conn,
        "cv-issue-impossible-date",
        json!({"volume": {"id": "333"}, "cover_date": "2004-02-31"}),
    )
    .await;
    mapping(
        &conn,
        impossible_date,
        impossible_date_identity,
        "confirmed",
    )
    .await;

    // 9: Feb 29 is only valid on a real leap year.
    let non_leap_feb_29 = issue(&conn, thread_id, "9", "unread", 9).await;
    let non_leap_feb_29_identity = issue_identity(
        &conn,
        "cv-issue-non-leap-feb29",
        json!({"volume": {"id": "333"}, "cover_date": "2001-02-29"}),
    )
    .await;
    mapping(
        &conn,
        non_leap_feb_29,
        non_leap_feb_29_identity,
        "confirmed",
    )
    .await;

    // Another reader's identically configured issue never appears.
    let foreign_thread = thread(&conn, stranger_id, "Foreign Series", 1).await;
    let foreign_issue = issue(&conn, foreign_thread, "1", "unread", 1).await;
    let foreign_identity = issue_identity(
        &conn,
        "cv-issue-foreign",
        json!({"volume": {"id": "111"}, "cover_date": "1988-03-01"}),
    )
    .await;
    mapping(&conn, foreign_issue, foreign_identity, "confirmed").await;

    let items = all_items(&state, &token).await;
    let by_id: HashMap<i64, &Value> = items
        .iter()
        .map(|item| (item["issue_id"].as_i64().unwrap(), item))
        .collect();
    assert_eq!(items.len(), 9, "every owned issue is returned exactly once");
    assert_eq!(by_id.len(), 9, "pagination must not repeat an issue");
    assert!(!by_id.contains_key(&(foreign_issue as i64)));

    let display = |issue_id: i32| {
        let item = by_id
            .get(&(issue_id as i64))
            .unwrap_or_else(|| panic!("missing issue {issue_id}"));
        (
            item["publisher"].as_str().map(str::to_owned),
            item["cover_year"].as_i64(),
        )
    };
    assert_eq!(display(exact), (Some("DC Comics".into()), Some(1988)));
    assert_eq!(display(mixed), (Some("Image Comics".into()), Some(2004)));
    assert_eq!(display(bad_date), (Some("Marvel".into()), None));
    assert_eq!(display(no_publisher), (None, Some(1999)));
    assert_eq!(display(contradictory), (None, Some(2001)));
    assert_eq!(display(empty), (None, None));
    assert_eq!(display(candidate), (None, None));
    // Publisher resolves independently; impossible dates do not yield a year.
    assert_eq!(display(impossible_date), (Some("Marvel".into()), None));
    assert_eq!(display(non_leap_feb_29), (Some("Marvel".into()), None));

    for item in &items {
        assert_eq!(item["thread_title"], "Mixed Volume Series");
        assert!(item["issue_number"].is_string());
        assert!(item["effective_tags"].is_array());
        assert!(item["facets"].is_array());
        for forbidden in [
            "Wrong Publisher",
            "Thread Candidate",
            "Issue Candidate",
            "Contradiction A",
            "Contradiction B",
        ] {
            assert_ne!(item["publisher"], forbidden, "{item:?}");
        }
    }
}
