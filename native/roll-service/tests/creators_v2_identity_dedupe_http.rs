#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed regressions for #6241: unmerged duplicate threads holding
//! the same confirmed ComicVine issue must count once per creator. The reported
//! production shape was two "Promethea #10" rows in different threads, both
//! mapped to ComicVine #46892, inflating read-unrated totals. These tests seed
//! only synthetic owned rows; no production data is read or changed. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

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
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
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

async fn ok(state: &Arc<AppState>, path: &str, token: &str, csrf: &str) -> Value {
    let (status, body) = send(state, get(path, token, csrf)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
    body
}

async fn detail(state: &Arc<AppState>, token: &str, csrf: &str) -> Value {
    ok(
        state,
        &format!("/api/v2/creators/{CREATOR_KEY}"),
        token,
        csrf,
    )
    .await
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

async fn issue(conn: &Conn, thread_id: i32, number: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'read', NOW(), $3) RETURNING id",
        &[&thread_id, &number, &1],
    )
    .await
    .unwrap()
    .get(0)
}

/// An owned but not-yet-read issue, the shape release adoption creates.
async fn unread_issue(conn: &Conn, thread_id: i32, number: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, 'unread', NOW(), $3) RETURNING id",
        &[&thread_id, &number, &1],
    )
    .await
    .unwrap()
    .get(0)
}

/// Shared catalog row whose canonical identity is the ComicVine issue.
async fn catalog_issue(conn: &Conn, identity_id: i32) -> i64 {
    conn.query_one(
        "INSERT INTO catalog_issues (canonical_external_identity_id, created_at, updated_at) \
         VALUES ($1, NOW(), NOW()) RETURNING id",
        &[&identity_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn link_catalog(conn: &Conn, issue_id: i32, catalog_issue_id: i64) {
    conn.execute(
        "UPDATE issues SET catalog_issue_id = $1 WHERE id = $2",
        &[&catalog_issue_id, &issue_id],
    )
    .await
    .unwrap();
}

/// One ComicVine issue identity credited to the same writer in every copy.
async fn identity(conn: &Conn, external_id: &str) -> i32 {
    let credits = json!([{"id": 42534, "name": "Todd Dezago", "role": "writer"}]);
    identity_with_credits(conn, external_id, credits).await
}

async fn identity_with_credits(conn: &Conn, external_id: &str, credits: Value) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities \
         (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
        &[&external_id, &json!({"creator_credits": credits})],
    )
    .await
    .unwrap()
    .get(0)
}

async fn series_identity(conn: &Conn, external_id: &str) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities \
         (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'series', $1, '{}'::json, NOW(), NOW()) RETURNING id",
        &[&external_id],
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

async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', NOW(), $1, $2, $3, $4)",
        &[&thread_id, &issue_id, &rating, &user_id],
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

/// The reported repro: #9 and #10 each live in two unmerged threads mapped to
/// one ComicVine identity each. Headline and visible list count each comic once.
#[tokio::test]
async fn unmerged_duplicate_threads_count_once_per_creator() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-6241-promethea").await;
    let conn = state.pool.get().await.unwrap();

    let mut canonical_ids = Vec::new();
    let mut duplicate_ids = Vec::new();
    for (number, external_id) in [("9", "cv-46891"), ("10", "cv-46892")] {
        let bare_thread = thread(&conn, user_id, "Promethea").await;
        let bare = issue(&conn, bare_thread, number).await;
        let variant_thread = thread(&conn, user_id, "Promethea (1999 - 2005)").await;
        let variant = issue(&conn, variant_thread, number).await;
        let shared = identity(&conn, external_id).await;
        map_identity(&conn, bare, shared).await;
        map_identity(&conn, variant, shared).await;
        canonical_ids.push(bare as i64);
        duplicate_ids.push(variant as i64);
    }
    let annual_thread = thread(&conn, user_id, "Promethea Annual").await;
    let annual = issue(&conn, annual_thread, "1").await;
    map_identity(&conn, annual, identity(&conn, "cv-46893").await).await;

    let detail_body = detail(&state, &token, &csrf).await;
    assert_eq!(
        detail_body["summary"]["read_unrated_count"], 3,
        "{detail_body:?}"
    );
    assert_eq!(detail_body["coverage"]["read_unrated_issues_total"], 3);
    let mut visible = issue_ids(&detail_body, "read_unrated_issues");
    visible.sort();
    let mut expected = canonical_ids.clone();
    expected.push(annual as i64);
    expected.sort();
    assert_eq!(visible, expected, "{detail_body:?}");
    for duplicate in &duplicate_ids {
        assert!(!visible.contains(duplicate), "{detail_body:?}");
    }
    // Series aggregates need ratings; none here, but shared credits collapse.
    assert_eq!(detail_body["series_groups_total"], 0, "{detail_body:?}");
    assert_eq!(detail_body["role_stats"][0]["issue_count"], 3);
    assert!(detail_body["rating_distribution"].is_null());

    // Scoped summary and full-library list share the same deduped denominator.
    let summaries = ok(
        &state,
        &format!("/api/v2/creators/summaries?keys={CREATOR_KEY}"),
        &token,
        &csrf,
    )
    .await;
    assert_eq!(
        summaries["coverage"], detail_body["coverage"],
        "{summaries:?}"
    );
    assert_eq!(summaries["summaries"][CREATOR_KEY]["read_unrated_count"], 3);
    let list = ok(&state, "/api/v2/creators", &token, &csrf).await;
    assert_eq!(list["coverage"], detail_body["coverage"], "{list:?}");

    // Drilldown denominators and edition-conflict audit use the same population.
    let drill = ok(
        &state,
        &format!("/api/v2/creators/{CREATOR_KEY}/metrics/read-unrated-count"),
        &token,
        &csrf,
    )
    .await;
    assert_eq!(drill["total_count"], 3, "{drill:?}");
    for row in drill["included_issues"].as_array().unwrap() {
        assert_ne!(row["missing_rating_cause"], "edition_conflict", "{row:?}");
    }

    // Reader rows are untouched: both live copies remain in the database.
    let owned = vec![canonical_ids[0] as i32, duplicate_ids[0] as i32];
    let live: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM issues \
             WHERE id = ANY($1::int[]) AND merged_into_issue_id IS NULL",
            &[&owned],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(live, 2);
}

/// A rating that lives only on the duplicate copy is carried to the canonical
/// issue instead of being dropped, and coverage agrees with the detail view.
#[tokio::test]
async fn rated_duplicate_evidence_is_carried_to_canonical() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-6241-rated-copy").await;
    let conn = state.pool.get().await.unwrap();

    let canonical_thread = thread(&conn, user_id, "Alpha Flight").await;
    let canonical = issue(&conn, canonical_thread, "36").await;
    let variant_thread = thread(&conn, user_id, "Alpha Flight Vol. 1 (1983 - 1994)").await;
    let variant = issue(&conn, variant_thread, "36").await;
    let shared = identity(&conn, "cv-26981").await;
    map_identity(&conn, canonical, shared).await;
    map_identity(&conn, variant, shared).await;
    rate(&conn, user_id, variant_thread, variant, 4.0).await;

    let body = detail(&state, &token, &csrf).await;
    assert_eq!(body["summary"]["ratings_count"], 1, "{body:?}");
    assert_eq!(body["summary"]["read_unrated_count"], 0, "{body:?}");
    assert_eq!(body["summary"]["average_rating"], 4.0, "{body:?}");
    assert_eq!(issue_ids(&body, "rated_issues"), vec![canonical as i64]);
    assert_eq!(body["coverage"]["rated_issues_total"], 1);
    assert_eq!(body["coverage"]["read_unrated_issues_total"], 0);
}

/// #7630: a release-adopted copy can carry only the shared catalog link
/// (`issues.catalog_issue_id` -> `catalog_issues.canonical_external_identity_id`)
/// instead of a direct ComicVine mapping. It is still the same comic as the
/// directly mapped owned copy, so the creator page shows one row: the rating
/// and read state are carried to the canonical issue, which is never listed as
/// both "read, not rated" and "upcoming".
#[tokio::test]
async fn catalog_linked_copy_is_the_same_comic() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-7630-catalog").await;
    let conn = state.pool.get().await.unwrap();

    let shared_thread = thread(&conn, user_id, "Tom Strong").await;
    let shared = identity(&conn, "cv-tom-strong-3").await;
    // The release-adopted copy is older, so it is the surviving canonical row.
    let release = unread_issue(&conn, shared_thread, "3").await;
    let catalog = catalog_issue(&conn, shared).await;
    link_catalog(&conn, release, catalog).await;
    // The owned copy is the one the reader actually read and rated.
    let owned = issue(&conn, shared_thread, "3").await;
    map_identity(&conn, owned, shared).await;
    rate(&conn, user_id, shared_thread, owned, 3.5).await;

    let body = detail(&state, &token, &csrf).await;
    assert_eq!(body["summary"]["ratings_count"], 1, "{body:?}");
    assert_eq!(body["summary"]["read_unrated_count"], 0, "{body:?}");
    assert_eq!(body["summary"]["upcoming_count"], 0, "{body:?}");
    assert_eq!(
        issue_ids(&body, "rated_issues"),
        vec![release as i64],
        "{body:?}"
    );
    assert_eq!(body["rated_issues"][0]["effective_rating"], 3.5, "{body:?}");
    assert_eq!(body["rated_issues"][0]["status"], "read", "{body:?}");
    assert!(
        issue_ids(&body, "read_unrated_issues").is_empty(),
        "{body:?}"
    );
    assert!(issue_ids(&body, "upcoming_issues").is_empty(), "{body:?}");
    assert_eq!(body["coverage"]["rated_issues_total"], 1, "{body:?}");
    assert_eq!(
        body["coverage"]["read_unrated_issues_total"], 0,
        "{body:?}"
    );
}

/// #7630: one issue is one row. An unread issue that already carries a rating
/// is listed under Rated with its true unread state, not repeated as Upcoming.
#[tokio::test]
async fn unread_rated_issue_is_listed_once() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-7630-partition").await;
    let conn = state.pool.get().await.unwrap();

    let rated_thread = thread(&conn, user_id, "Supreme").await;
    let rated = unread_issue(&conn, rated_thread, "63").await;
    map_identity(&conn, rated, identity(&conn, "cv-supreme-63").await).await;
    rate(&conn, user_id, rated_thread, rated, 3.5).await;

    let upcoming_thread = thread(&conn, user_id, "Supreme").await;
    let upcoming = unread_issue(&conn, upcoming_thread, "64").await;
    map_identity(&conn, upcoming, identity(&conn, "cv-supreme-64").await).await;

    let body = detail(&state, &token, &csrf).await;
    assert_eq!(
        issue_ids(&body, "rated_issues"),
        vec![rated as i64],
        "{body:?}"
    );
    assert_eq!(body["rated_issues"][0]["status"], "unread", "{body:?}");
    assert_eq!(
        issue_ids(&body, "upcoming_issues"),
        vec![upcoming as i64],
        "{body:?}"
    );
    assert_eq!(body["summary"]["upcoming_count"], 1, "{body:?}");
}

/// Deduplication is by confirmed identity only: two different ComicVine issues
/// held by one creator remain two comics even if titles or numbers match.
#[tokio::test]
async fn distinct_identities_remain_distinct() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-6241-distinct").await;
    let conn = state.pool.get().await.unwrap();

    let first_thread = thread(&conn, user_id, "Alpha Flight").await;
    let first = issue(&conn, first_thread, "37").await;
    map_identity(&conn, first, identity(&conn, "cv-26982").await).await;
    let second_thread = thread(&conn, user_id, "Alpha Flight Vol. 1 (1983 - 1994)").await;
    let second = issue(&conn, second_thread, "37").await;
    map_identity(&conn, second, identity(&conn, "cv-26983").await).await;

    let body = detail(&state, &token, &csrf).await;
    assert_eq!(body["summary"]["read_unrated_count"], 2, "{body:?}");
    assert_eq!(body["coverage"]["read_unrated_issues_total"], 2);
    let mut ids = issue_ids(&body, "read_unrated_issues");
    ids.sort();
    assert_eq!(ids, vec![first as i64, second as i64], "{body:?}");
}

/// Suppression is user-scoped: two readers owning the same ComicVine issue each
/// see their own copy, never each other's.
#[tokio::test]
async fn identity_dedupe_is_user_scoped() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("crv2-6241-owner-a").await;
    let username_b = format!(
        "crv2-6241-owner-b-{}-{}",
        std::process::id(),
        unique_suffix()
    );
    let (token_b, csrf_b, user_b) = register_user(&state, &username_b).await;
    let conn = state.pool.get().await.unwrap();
    let shared = identity(&conn, "cv-supreme-52b").await;

    let thread_a = thread(&conn, user_a, "Supreme").await;
    let issue_a = issue(&conn, thread_a, "52B").await;
    map_identity(&conn, issue_a, shared).await;
    let thread_b = thread(&conn, user_b, "Supreme (Vol. 1)").await;
    let issue_b = issue(&conn, thread_b, "52B").await;
    map_identity(&conn, issue_b, shared).await;

    let a = detail(&state, &token_a, &csrf_a).await;
    let b = detail(&state, &token_b, &csrf_b).await;
    assert_eq!(issue_ids(&a, "read_unrated_issues"), vec![issue_a as i64]);
    assert_eq!(issue_ids(&b, "read_unrated_issues"), vec![issue_b as i64]);
    assert_eq!(a["summary"]["read_unrated_count"], 1);
    assert_eq!(b["summary"]["read_unrated_count"], 1);
}

/// The reported Alpha Flight comparison: #36/#37 appear in two unmerged
/// threads each. Shared credits must be counted once per creator on both sides.
#[tokio::test]
async fn comparison_counts_shared_credits_once() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-6241-comparison").await;
    let conn = state.pool.get().await.unwrap();
    let credits = json!([
        {"id": 42534, "name": "Todd Dezago", "role": "writer"},
        {"id": 42535, "name": "Alan Milgrom", "role": "penciler"}
    ]);
    let mut canonical_ids = Vec::new();
    for (number, external_id) in [("36", "cv-26981"), ("37", "cv-26982")] {
        let bare_thread = thread(&conn, user_id, "Alpha Flight").await;
        let bare = issue(&conn, bare_thread, number).await;
        let variant_thread = thread(&conn, user_id, "Alpha Flight Vol. 1 (1983 - 1994)").await;
        let variant = issue(&conn, variant_thread, number).await;
        let shared = identity_with_credits(&conn, external_id, credits.clone()).await;
        map_identity(&conn, bare, shared).await;
        map_identity(&conn, variant, shared).await;
        canonical_ids.push(bare as i64);
    }

    let comparison = ok(
        &state,
        "/api/v2/creators/compare?keys=creator:42534,creator:42535",
        &token,
        &csrf,
    )
    .await;
    for key in ["creator:42534", "creator:42535"] {
        let item = &comparison["comparisons"][key];
        assert_eq!(item["read_unrated_count"], 2, "{comparison:?}");
        let mut refs = issue_ids(item, "read_unrated_issue_refs");
        refs.sort();
        assert_eq!(refs, canonical_ids, "{comparison:?}");
    }
    let detail_body = detail(&state, &token, &csrf).await;
    assert_eq!(
        comparison["coverage"], detail_body["coverage"],
        "{comparison:?}"
    );
}

/// A shared series-level identity is not a comic identity: two issues in that
/// series must stay distinct even when both map to the same ComicVine volume.
#[tokio::test]
async fn shared_series_identity_does_not_collapse_distinct_issues() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-6241-series").await;
    let conn = state.pool.get().await.unwrap();
    let volume = series_identity(&conn, "cv-volume-1696").await;

    let first_thread = thread(&conn, user_id, "Alpha Flight").await;
    let first = issue(&conn, first_thread, "36").await;
    map_identity(&conn, first, identity(&conn, "cv-issue-26981").await).await;
    map_identity(&conn, first, volume).await;
    let second_thread = thread(&conn, user_id, "Alpha Flight (Vol. 2)").await;
    let second = issue(&conn, second_thread, "36").await;
    map_identity(&conn, second, identity(&conn, "cv-issue-26982").await).await;
    map_identity(&conn, second, volume).await;

    let body = detail(&state, &token, &csrf).await;
    assert_eq!(body["summary"]["read_unrated_count"], 2, "{body:?}");
    assert_eq!(body["coverage"]["read_unrated_issues_total"], 2);
    let mut ids = issue_ids(&body, "read_unrated_issues");
    ids.sort();
    assert_eq!(ids, vec![first as i64, second as i64], "{body:?}");
}
