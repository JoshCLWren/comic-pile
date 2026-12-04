#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed regressions for #3580: creator analytics must project
//! only live reader issues. The #4653 reconciliation flow keeps a duplicate as
//! recoverable history (`issues.merged_into_issue_id`) after moving its rating
//! and mapping evidence to the canonical issue. `creators_v2::load_library`
//! used to load that retained row anyway, exposing the same comic twice under
//! two series-name variants (rated beside read-unrated). These tests seed only
//! synthetic owned rows; no production data is read or changed. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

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

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);
const CREATOR_KEY: &str = "creator:42534";
type Conn = deadpool_postgres::Object;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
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
                        NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)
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
        .expect("csrf cookie")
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

async fn register_extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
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

fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap()
}

async fn detail(state: &Arc<AppState>, token: &str, csrf: &str) -> Value {
    let (status, body) = send(
        state,
        get(&format!("/api/v2/creators/{CREATOR_KEY}"), token, csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

async fn summaries(state: &Arc<AppState>, token: &str, csrf: &str) -> Value {
    let (status, body) = send(
        state,
        get(
            &format!("/api/v2/creators/summaries?keys={CREATOR_KEY}"),
            token,
            csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

async fn drill(state: &Arc<AppState>, token: &str, csrf: &str) -> Value {
    let (status, body) = send(
        state,
        get(
            &format!("/api/v2/creators/{CREATOR_KEY}/metrics/read-unrated-count"),
            token,
            csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body
}

async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, \
         manual_creator_credits) VALUES ($1, 0, 1, 'active', $2, '[]'::jsonb) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'read', NOW(), $3) RETURNING id",
        &[&thread_id, &number, &position],
    )
    .await
    .unwrap()
    .get(0)
}

fn writer() -> Value {
    json!([{"id": 42534, "name": "Todd Dezago", "role": "writer"}])
}

async fn identity(conn: &Conn, external_id: &str) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities \
         (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
        &[&external_id, &json!({"creator_credits": writer()})],
    )
    .await
    .unwrap()
    .get(0)
}

async fn map_identity(conn: &Conn, issue_id: i32, identity_id: i32) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) \
         VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity_id],
    )
    .await
    .unwrap();
}

async fn credit_identity(conn: &Conn, issue_id: i32, external_id: &str) {
    let identity_id = identity(conn, external_id).await;
    map_identity(conn, issue_id, identity_id).await;
}

async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', NOW(), $1, $2, $3, $4)",
        &[&thread_id, &issue_id, &rating, &user_id],
    )
    .await
    .unwrap();
}

async fn merge_into(conn: &Conn, duplicate: i32, canonical: i32) {
    conn.execute(
        "UPDATE issues SET merged_into_issue_id = $1, merged_at = NOW() WHERE id = $2",
        &[&canonical, &duplicate],
    )
    .await
    .unwrap();
}

async fn unmerge(conn: &Conn, issue_id: i32) {
    conn.execute(
        "UPDATE issues SET merged_into_issue_id = NULL, merged_at = NULL WHERE id = $1",
        &[&issue_id],
    )
    .await
    .unwrap();
}

fn issue_ids(body: &Value, key: &str) -> Vec<i64> {
    body[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["issue_id"].as_i64().unwrap())
        .collect()
}

fn row_titles(body: &Value, key: &str) -> Vec<String> {
    body[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["thread_title"].as_str().unwrap().to_owned())
        .collect()
}

fn series_titles(body: &Value) -> Vec<String> {
    body["series_groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["thread_title"].as_str().unwrap().to_owned())
        .collect()
}

/// The reported shape: a canonical rated row and a reconciliation duplicate
/// whose rate event was moved away, both credited to one writer under two
/// series-name variants. #6241 also collapses the live copies by ComicVine
/// identity, and a genuinely distinct edition stays visible.
#[tokio::test]
async fn merged_duplicate_is_suppressed_beside_rated_canonical() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-3580-detail").await;
    let conn = state.pool.get().await.unwrap();

    let canonical_thread = thread(&conn, user_id, "X-Men Unlimited").await;
    let canonical = issue(&conn, canonical_thread, "21", 1).await;
    let shared = identity(&conn, "cv-xmen-unlimited-21").await;
    map_identity(&conn, canonical, shared).await;
    rate(&conn, user_id, canonical_thread, canonical, 3.0).await;

    let duplicate_thread = thread(&conn, user_id, "X-Men Unlimited (Vol. 1) (1993 - 2003)").await;
    let duplicate = issue(&conn, duplicate_thread, "21", 1).await;
    map_identity(&conn, duplicate, shared).await;

    let distinct_thread = thread(&conn, user_id, "Uncanny X-Men").await;
    let distinct = issue(&conn, distinct_thread, "21", 1).await;
    credit_identity(&conn, distinct, "cv-uncanny-xmen-21").await;
    rate(&conn, user_id, distinct_thread, distinct, 5.0).await;

    // Before reconciliation both rows are live, but they already share one
    // identity, so creator analytics projects the rated canonical only.
    let before = detail(&state, &token, &csrf).await;
    assert_eq!(before["summary"]["ratings_count"], 2, "{before:?}");
    assert_eq!(before["summary"]["read_unrated_count"], 0, "{before:?}");
    let rated_before = issue_ids(&before, "rated_issues");
    assert!(
        rated_before.contains(&(canonical as i64)),
        "{rated_before:?}"
    );
    assert!(
        rated_before.contains(&(distinct as i64)),
        "{rated_before:?}"
    );
    assert!(
        issue_ids(&before, "read_unrated_issues").is_empty(),
        "{before:?}"
    );
    let rated_titles_before = row_titles(&before, "rated_issues");
    assert!(
        rated_titles_before.iter().any(|t| t == "X-Men Unlimited"),
        "{rated_titles_before:?}"
    );
    assert!(row_titles(&before, "read_unrated_issues").is_empty());

    merge_into(&conn, duplicate, canonical).await;

    let after = detail(&state, &token, &csrf).await;
    let rated = issue_ids(&after, "rated_issues");
    assert_eq!(rated.len(), 2, "{after:?}");
    assert!(rated.contains(&(canonical as i64)), "{rated:?}");
    assert!(rated.contains(&(distinct as i64)), "{rated:?}");
    assert!(!rated.contains(&(duplicate as i64)), "{rated:?}");
    assert!(
        issue_ids(&after, "read_unrated_issues").is_empty(),
        "{after:?}"
    );
    assert_eq!(after["summary"]["ratings_count"], 2, "{after:?}");
    assert_eq!(after["summary"]["read_unrated_count"], 0, "{after:?}");
    assert_eq!(after["coverage"]["rated_issues_total"], 2);
    assert_eq!(after["coverage"]["read_unrated_issues_total"], 0);
    let rated_titles = row_titles(&after, "rated_issues");
    assert!(
        rated_titles.iter().any(|t| t == "X-Men Unlimited"),
        "{rated_titles:?}"
    );
    let titles = series_titles(&after);
    assert!(titles.iter().any(|t| t == "X-Men Unlimited"));
    assert!(titles.iter().any(|t| t == "Uncanny X-Men"));
    assert!(
        !titles
            .iter()
            .any(|t| t == "X-Men Unlimited (Vol. 1) (1993 - 2003)"),
        "{titles:?}"
    );

    // Scoped, summary and full-library paths share the same suppression.
    let scoped = summaries(&state, &token, &csrf).await;
    assert_eq!(scoped["coverage"], after["coverage"], "{scoped:?}");
    assert_eq!(
        scoped["summaries"][CREATOR_KEY]["ratings_count"], 2,
        "{scoped:?}"
    );
    assert_eq!(
        scoped["summaries"][CREATOR_KEY]["read_unrated_count"], 0,
        "{scoped:?}"
    );
    let (status, list) = send(&state, get("/api/v2/creators", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    assert_eq!(list["coverage"], after["coverage"], "{list:?}");
}

/// #6241: unmerged rows sharing a confirmed ComicVine identity are one comic.
/// They are not collapsed by name alone; the provider identity decides.
#[tokio::test]
async fn unmerged_same_identity_rows_share_one_canonical() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-3580-unmerged").await;
    let conn = state.pool.get().await.unwrap();

    let bare_thread = thread(&conn, user_id, "Supreme").await;
    let bare = issue(&conn, bare_thread, "52B", 1).await;
    let variant_thread = thread(&conn, user_id, "Supreme (Vol. 1) (1992 - 1998)").await;
    let variant = issue(&conn, variant_thread, "52B", 1).await;
    let shared = identity(&conn, "cv-supreme-52b").await;
    map_identity(&conn, bare, shared).await;
    map_identity(&conn, variant, shared).await;
    rate(&conn, user_id, bare_thread, bare, 4.0).await;

    let body = detail(&state, &token, &csrf).await;
    assert_eq!(
        issue_ids(&body, "rated_issues"),
        vec![bare as i64],
        "{body:?}"
    );
    assert!(
        issue_ids(&body, "read_unrated_issues").is_empty(),
        "{body:?}"
    );
    assert_eq!(body["summary"]["ratings_count"], 1);
    assert_eq!(body["summary"]["read_unrated_count"], 0);
    assert_eq!(body["coverage"]["rated_issues_total"], 1);
    assert_eq!(body["coverage"]["read_unrated_issues_total"], 0);
    assert_eq!(row_titles(&body, "rated_issues"), vec!["Supreme"]);
    assert!(!series_titles(&body)
        .iter()
        .any(|title| title == "Supreme (Vol. 1) (1992 - 1998)"));
}

/// The read-without-rating edition-conflict audit must not count either a
/// reconciliation-suppressed or an identity-deduplicated duplicate as a peer.
#[tokio::test]
async fn merged_peer_is_ignored_by_unrated_edition_conflict_audit() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-3580-audit").await;
    let conn = state.pool.get().await.unwrap();

    let kept_thread = thread(&conn, user_id, "Alpha Flight").await;
    let kept = issue(&conn, kept_thread, "29", 1).await;
    let duplicate_thread = thread(&conn, user_id, "Alpha Flight (Vol. 1) (1983 - 1994)").await;
    let duplicate = issue(&conn, duplicate_thread, "29", 1).await;
    let shared = identity(&conn, "cv-alpha-flight-29").await;
    map_identity(&conn, kept, shared).await;
    map_identity(&conn, duplicate, shared).await;

    let before = drill(&state, &token, &csrf).await;
    assert_eq!(before["total_count"], 1, "{before:?}");
    for row in before["included_issues"].as_array().unwrap() {
        assert_eq!(row["missing_rating_cause"], "no_source_rating", "{row:?}");
    }

    merge_into(&conn, duplicate, kept).await;

    let after = drill(&state, &token, &csrf).await;
    assert_eq!(after["total_count"], 1, "{after:?}");
    let included = after["included_issues"].as_array().unwrap();
    assert_eq!(included.len(), 1, "{after:?}");
    assert_eq!(
        included[0]["issue_id"].as_i64(),
        Some(kept as i64),
        "{after:?}"
    );
    assert_eq!(
        included[0]["missing_rating_cause"], "no_source_rating",
        "{after:?}"
    );
}

/// Ownership stays isolated. Undoing a reconciliation restores the retained
/// row without touching any rating, but identity dedupe still keeps one row
/// per comic in creator projections.
#[tokio::test]
async fn ownership_isolated_and_suppression_is_reversible() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("crv2-3580-owner-a").await;
    let (token_b, csrf_b, user_b) = register_extra_user(&state, "crv2-3580-owner-b").await;
    let conn = state.pool.get().await.unwrap();

    let canonical_thread = thread(&conn, user_a, "X-Factor").await;
    let canonical = issue(&conn, canonical_thread, "103", 1).await;
    let shared = identity(&conn, "cv-xfactor-103").await;
    map_identity(&conn, canonical, shared).await;
    rate(&conn, user_a, canonical_thread, canonical, 3.0).await;

    let duplicate_thread = thread(&conn, user_a, "X-Factor (Vol. 1) (1986 - 1998)").await;
    let duplicate = issue(&conn, duplicate_thread, "103", 1).await;
    map_identity(&conn, duplicate, shared).await;
    merge_into(&conn, duplicate, canonical).await;

    let thread_b = thread(&conn, user_b, "X-Factor B").await;
    let b_issue = issue(&conn, thread_b, "103", 1).await;
    map_identity(&conn, b_issue, shared).await;
    rate(&conn, user_b, thread_b, b_issue, 2.0).await;

    let a = detail(&state, &token_a, &csrf_a).await;
    assert_eq!(a["summary"]["ratings_count"], 1, "{a:?}");
    assert_eq!(a["summary"]["average_rating"], 3.0, "{a:?}");
    assert_eq!(a["summary"]["read_unrated_count"], 0, "{a:?}");
    assert_eq!(issue_ids(&a, "rated_issues"), vec![canonical as i64]);

    let b = detail(&state, &token_b, &csrf_b).await;
    assert_eq!(b["summary"]["ratings_count"], 1, "{b:?}");
    assert_eq!(b["summary"]["average_rating"], 2.0, "{b:?}");
    assert_eq!(issue_ids(&b, "rated_issues"), vec![b_issue as i64]);

    unmerge(&conn, duplicate).await;
    let restored = detail(&state, &token_a, &csrf_a).await;
    assert_eq!(issue_ids(&restored, "rated_issues"), vec![canonical as i64]);
    assert!(
        issue_ids(&restored, "read_unrated_issues").is_empty(),
        "{restored:?}"
    );
    let live: bool = conn
        .query_one(
            "SELECT merged_into_issue_id IS NULL FROM issues WHERE id = $1",
            &[&duplicate],
        )
        .await
        .unwrap()
        .get(0);
    assert!(live);
    let b_after = detail(&state, &token_b, &csrf_b).await;
    assert_eq!(b_after["summary"]["average_rating"], 2.0, "{b_after:?}");
}
