#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for the native `/api/v2/creators` reads
//! (#4836). Seeds real `integer` rows (issues, threads, events, external
//! identities, mappings) to exercise column decoding, SQL scoping and coverage. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, db::transfer::measure, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

#[path = "creators_v2_http/keyset.rs"]
mod keyset;
#[path = "creators_v2_http/support.rs"]
mod support;
use support::{register_extra_user, setup_user};

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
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
    if let Some(body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

type Conn = deadpool_postgres::Object;

async fn thread(conn: &Conn, user_id: i32, title: &str, manual: Option<Value>) -> i32 {
    let manual = manual.unwrap_or_else(|| json!([]));
    let id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id) \
             VALUES ($1, 0, 1, 'active', $2) RETURNING id",
            &[&title, &user_id],
        )
        .await
        .unwrap()
        .get(0);
    let mut position: i32 = 0;
    for item in manual.as_array().into_iter().flatten() {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let roles: Vec<Option<String>> = match item.get("roles").and_then(Value::as_array) {
            Some(roles) if !roles.is_empty() => roles
                .iter()
                .map(|r| r.as_str().map(str::to_owned))
                .collect(),
            _ => vec![None],
        };
        for role in roles {
            conn.execute("INSERT INTO thread_manual_credits (thread_id, name, role, person_comicvine_id, \"position\") VALUES ($1, $2, $3, NULL, $4)", &[&id, &name.to_owned(), &role, &position]).await.unwrap();
            position += 1;
        }
    }
    id
}

async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

async fn credit_identity(conn: &Conn, issue_id: i32, external_id: &str, credits: Value) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &json!({"creator_credits": credits})],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at) VALUES ($1, $2, 'confirmed', NOW(), NOW())",
        &[&issue_id, &identity],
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

fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    authed("GET", path, token, csrf, None)
}

fn writer(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name, "role": "writer"})
}

fn cover(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name, "role": "cover"})
}

struct Seed {
    thread_a: i32,
}

/// Library: creator 100 writes A#1 (read, 4.5), A#2 (read, unrated), A#3
/// (unread) and only covers A#4 (read, 2.0); creator 200 writes B#1 (read, 3.0)
/// via the thread's manual credits; one issue has no credit metadata at all.
async fn seed(conn: &Conn, user_id: i32) -> Seed {
    let thread_a = thread(conn, user_id, "Series A", None).await;
    let a1 = issue(conn, thread_a, "1", 1, "read").await;
    let a2 = issue(conn, thread_a, "2", 2, "read").await;
    let a3 = issue(conn, thread_a, "3", 3, "unread").await;
    let a4 = issue(conn, thread_a, "4", 4, "read").await;
    credit_identity(conn, a1, "910001", json!([writer(100, "Writer One")])).await;
    credit_identity(conn, a2, "910002", json!([writer(100, "Writer One")])).await;
    credit_identity(conn, a3, "910003", json!([writer(100, "Writer One")])).await;
    credit_identity(conn, a4, "910004", json!([cover(100, "Writer One")])).await;
    rate(conn, user_id, thread_a, a1, 4.5).await;
    rate(conn, user_id, thread_a, a4, 2.0).await;
    let thread_b = thread(
        conn,
        user_id,
        "Series B",
        Some(json!([{"name": "Manual Maker", "roles": ["writer"]}])),
    )
    .await;
    let b1 = issue(conn, thread_b, "1", 1, "read").await;
    rate(conn, user_id, thread_b, b1, 3.0).await;
    let thread_c = thread(conn, user_id, "Series C", None).await;
    issue(conn, thread_c, "1", 1, "read").await;
    Seed { thread_a }
}

#[tokio::test]
async fn every_operation_requires_authentication() {
    let (state, _token, _csrf, _user_id, _guard) = setup_user("crv2-auth").await;
    for path in [
        "/api/v2/creators",
        "/api/v2/creators/summaries?keys=creator:1",
        "/api/v2/creators/compare?keys=creator:1,creator:2",
        "/api/v2/creators/discoveries",
        "/api/v2/creators/team-chemistry",
        "/api/v2/creators/creator:1",
        "/api/v2/creators/creator:1/series/thread:1/issues",
        "/api/v2/creators/creator:1/metrics/average-rating",
    ] {
        let (status, body) = send(
            &state,
            Request::builder()
                .method("GET")
                .uri(path)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {body:?}");
    }
}

#[tokio::test]
async fn loader_reads_integer_columns_and_scoped_reads_match_full_library() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-load").await;
    let conn = state.pool.get().await.unwrap();
    let seeded = seed(&conn, user_id).await;

    // Full-library path (Rust-computed coverage, real integer rows).
    let (status, list) = send(&state, get("/api/v2/creators", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{list:?}");
    let items = list["items"].as_array().unwrap();
    let by_key = |key: &str| items.iter().find(|i| i["canonical_creator_key"] == key);
    let one = by_key("creator:100").expect("creator 100 listed");
    // Cover-only issue 4 is excluded from the headline average: only a1 counts.
    assert_eq!(one["ratings_count"], 1);
    assert_eq!(one["average_rating"], 4.5);
    let manual_key = items
        .iter()
        .map(|i| i["canonical_creator_key"].as_str().unwrap())
        .find(|k| *k != "creator:100")
        .expect("manual creator listed")
        .to_string();

    // Scoped path (SQL-filtered library + SQL coverage totals) must agree.
    let (status, summaries) = send(
        &state,
        get(
            &format!("/api/v2/creators/summaries?keys=creator:100,{manual_key}"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summaries:?}");
    assert_eq!(summaries["coverage"], list["coverage"]);
    let summary = &summaries["summaries"]["creator:100"];
    assert_eq!(summary["ratings_count"], 1);
    assert_eq!(summary["average_rating"], 4.5);
    assert_eq!(summary["read_unrated_count"], 1);
    assert_eq!(summary["upcoming_count"], 1);
    assert_eq!(summaries["summaries"][&manual_key]["average_rating"], 3.0);
    assert_eq!(list["coverage"]["rated_issues_total"], 3);
    assert_eq!(list["coverage"]["rated_issues_with_creator_metadata"], 3);
    assert_eq!(list["coverage"]["read_unrated_issues_total"], 2);
    assert_eq!(
        list["coverage"]["read_unrated_issues_with_creator_metadata"],
        1
    );

    let (status, detail) = send(&state, get("/api/v2/creators/creator:100", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    assert_eq!(detail["coverage"], list["coverage"]);
    assert_eq!(detail["summary"]["ratings_count"], 1);
    assert_eq!(detail["series_groups_total"], 1);

    let (status, series) = send(
        &state,
        get(
            &format!(
                "/api/v2/creators/creator:100/series/thread:{}/issues",
                seeded.thread_a
            ),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{series:?}");
    assert_eq!(series["thread_id"], seeded.thread_a);

    let (status, drill) = send(
        &state,
        get(
            "/api/v2/creators/creator:100/metrics/read-unrated-count",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{drill:?}");
    assert_eq!(drill["total_count"], 1, "{drill:?}");
    let drilled = drill["included_issues"].as_array().unwrap();
    assert_eq!(drilled.len(), 1);
    assert_eq!(drilled[0]["missing_rating_cause"], "no_source_rating");

    let (status, _) = send(&state, get("/api/v2/creators/creator:999", &token, &csrf)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, compare) = send(
        &state,
        get(
            &format!("/api/v2/creators/compare?keys=creator:100,{manual_key}"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{compare:?}");
    let (status, _) = send(&state, get("/api/v2/creators/discoveries", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(
        &state,
        get("/api/v2/creators/team-chemistry", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn creators_are_isolated_per_user() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-iso").await;
    let (token2, csrf2, user2) = register_extra_user(&state, "crv2-iso2").await;
    let conn = state.pool.get().await.unwrap();
    seed(&conn, user_id).await;
    let (status, body) = send(&state, get("/api/v2/creators/creator:100", &token2, &csrf2)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    let (status, body) = send(&state, get("/api/v2/creators", &token2, &csrf2)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 0);
    let (status, body) = send(&state, get("/api/v2/creators/creator:100", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let _ = user2;
}

/// #3231 rehearsal: two readers confirm the same external identity (shared
/// provider metadata) and a distinct edition, while ratings and issue rows stay
/// private. The creator projection must expose the shared creator to both
/// readers but never one reader's rating or edition through the other.
#[tokio::test]
async fn two_reader_shared_identity_creator_projection_is_owner_isolated() {
    let (state, token_a, csrf_a, user_a, _guard) = setup_user("crv2-rehearsal-a").await;
    let (token_b, csrf_b, user_b) = register_extra_user(&state, "crv2-rehearsal-b").await;
    let conn = state.pool.get().await.unwrap();

    let thread_a = thread(&conn, user_a, "Rehearsal A", None).await;
    let a1 = issue(&conn, thread_a, "1", 1, "read").await;
    let catalog_series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
             (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', '4050-9000', '{}'::json, NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO catalog_series \
         (id, canonical_external_identity_id, created_at, updated_at) \
         VALUES (9101, $1, NOW(), NOW())",
        &[&catalog_series_identity],
    )
    .await
    .unwrap();
    let catalog_issue: i64 = conn
        .query_one(
            "INSERT INTO catalog_issues \
             (canonical_external_identity_id, catalog_series_id, created_at, updated_at) \
             VALUES ($1, 9101, NOW(), NOW()) RETURNING id",
            &[&catalog_series_identity],
        )
        .await
        .unwrap()
        .get(0);
    // A catalog-only issue with no confirmed mapping must not contribute any
    // creator credit to the projection.
    issue(&conn, thread_a, "2", 2, "unread").await;
    conn.execute(
        "UPDATE issues SET catalog_issue_id = $1 WHERE issue_number = '2' AND thread_id = $2",
        &[&catalog_issue, &thread_a],
    )
    .await
    .unwrap();

    // One external identity, confirmed by both readers: provider metadata is
    // shared once, personal state never is.
    let shared: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
             (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', '910030', $1, NOW(), NOW()) RETURNING id",
            &[&json!({"creator_credits": [writer(100, "Shared Writer")]})],
        )
        .await
        .unwrap()
        .get(0);
    let thread_b = thread(&conn, user_b, "Rehearsal B", None).await;
    let b1 = issue(&conn, thread_b, "1", 1, "read").await;
    for issue_id in [a1, b1] {
        conn.execute(
            "INSERT INTO issue_external_identity_mappings \
             (issue_id, external_identity_id, status, created_at, updated_at) \
             VALUES ($1, $2, 'confirmed', NOW(), NOW())",
            &[&issue_id, &shared],
        )
        .await
        .unwrap();
    }
    rate(&conn, user_a, thread_a, a1, 4.0).await;
    rate(&conn, user_b, thread_b, b1, 2.0).await;

    // Reader B alone owns a distinct edition with a different creator.
    let b2 = issue(&conn, thread_b, "2", 2, "read").await;
    credit_identity(&conn, b2, "910010", json!([writer(200, "Edition Writer")])).await;
    rate(&conn, user_b, thread_b, b2, 5.0).await;

    let (status, list_a) = send(&state, get("/api/v2/creators", &token_a, &csrf_a)).await;
    assert_eq!(status, StatusCode::OK, "{list_a:?}");
    let (status, list_b) = send(&state, get("/api/v2/creators", &token_b, &csrf_b)).await;
    assert_eq!(status, StatusCode::OK, "{list_b:?}");

    let items_a = list_a["items"].as_array().unwrap();
    let items_b = list_b["items"].as_array().unwrap();
    let find = |items: &[Value], key: &str| {
        items
            .iter()
            .find(|i| i["canonical_creator_key"] == key)
            .cloned()
    };
    let shared_a = find(items_a, "creator:100").expect("shared creator visible to A");
    let shared_b = find(items_b, "creator:100").expect("shared creator visible to B");
    assert_eq!(shared_a["ratings_count"], 1);
    assert_eq!(shared_b["ratings_count"], 1);
    assert_eq!(
        shared_a["average_rating"], 4.0,
        "A's rating must stay private"
    );
    assert_eq!(
        shared_b["average_rating"], 2.0,
        "B's rating must stay private"
    );
    assert!(
        find(items_a, "creator:200").is_none(),
        "B's distinct edition leaked to A: {list_a:?}"
    );
    assert!(
        find(items_b, "creator:200").is_some(),
        "B's own distinct edition must remain visible: {list_b:?}"
    );
    assert_eq!(list_a["coverage"]["rated_issues_total"], 1);
    assert_eq!(list_b["coverage"]["rated_issues_total"], 2);
    let _ = user_a;
    let _ = user_b;
}

#[tokio::test]
async fn invalid_requests_map_to_validation_and_bad_request() {
    let (state, token, csrf, _user_id, _guard) = setup_user("crv2-422").await;
    let (status, _) = send(&state, get("/api/v2/creators/not-a-key", &token, &csrf)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(
        &state,
        get("/api/v2/creators/summaries?keys=bad", &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(&state, get("/api/v2/creators?limit=0", &token, &csrf)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// Seeds two comicvine identities per issue (a duplicate join: each issue is
/// reachable through two confirmed mappings, each carrying two credits) and two
/// rate events on one issue, then asserts the compare banner invariant
/// `with_creator_metadata <= total` for every group (#3717).
#[tokio::test]
async fn compare_coverage_numerators_never_exceed_denominators_with_duplicate_joins() {
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-dupjoin-a").await;
    let (token_b, csrf_b, user_b) = register_extra_user(&state, "crv2-dupjoin-b").await;
    let conn = state.pool.get().await.unwrap();

    let credits = json!([writer(100, "Writer One"), writer(200, "Writer Two")]);
    let thread_a = thread(&conn, user_id, "Duplicate Join A", None).await;
    // Rated, two identities x two credits, rated twice.
    let rated_dup = issue(&conn, thread_a, "1", 1, "read").await;
    credit_identity(&conn, rated_dup, "910021", credits.clone()).await;
    credit_identity(&conn, rated_dup, "910022", credits.clone()).await;
    rate(&conn, user_id, thread_a, rated_dup, 4.0).await;
    rate(&conn, user_id, thread_a, rated_dup, 5.0).await;
    // Rated, no creator metadata at all.
    let rated_bare = issue(&conn, thread_a, "2", 2, "read").await;
    rate(&conn, user_id, thread_a, rated_bare, 3.0).await;
    // Read and unrated, duplicate join.
    let read_dup = issue(&conn, thread_a, "3", 3, "read").await;
    credit_identity(&conn, read_dup, "910023", credits.clone()).await;
    credit_identity(&conn, read_dup, "910024", credits.clone()).await;
    // Unread, duplicate join, plus one unread issue without metadata.
    let unread_dup = issue(&conn, thread_a, "4", 4, "unread").await;
    credit_identity(&conn, unread_dup, "910025", credits.clone()).await;
    credit_identity(&conn, unread_dup, "910026", credits.clone()).await;
    issue(&conn, thread_a, "5", 5, "unread").await;

    // Reader B maps one unread issue to reader A's identity (shared catalog row).
    let thread_b = thread(&conn, user_b, "Duplicate Join B", None).await;
    let b_unread = issue(&conn, thread_b, "1", 1, "unread").await;
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at) \
         SELECT $1, e.id, 'confirmed', NOW(), NOW() \
         FROM external_identities e WHERE e.external_id = '910025'",
        &[&b_unread],
    )
    .await
    .unwrap();

    let path = "/api/v2/creators/compare?keys=creator:100,creator:200";
    let (status, a) = send(&state, get(path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{a:?}");
    let cov = &a["coverage"];
    for (total, with) in [
        ("rated_issues_total", "rated_issues_with_creator_metadata"),
        (
            "read_unrated_issues_total",
            "read_unrated_issues_with_creator_metadata",
        ),
        ("unread_issues_total", "unread_issues_with_creator_metadata"),
    ] {
        assert!(
            cov[with].as_i64().unwrap() <= cov[total].as_i64().unwrap(),
            "{with} exceeds {total}: {cov:?}"
        );
    }
    assert_eq!(cov["rated_issues_total"], 2, "{cov:?}");
    assert_eq!(cov["rated_issues_with_creator_metadata"], 1, "{cov:?}");
    assert_eq!(cov["read_unrated_issues_total"], 1, "{cov:?}");
    assert_eq!(
        cov["read_unrated_issues_with_creator_metadata"], 1,
        "{cov:?}"
    );
    assert_eq!(cov["unread_issues_total"], 2, "{cov:?}");
    assert_eq!(cov["unread_issues_with_creator_metadata"], 1, "{cov:?}");
    assert_eq!(cov["ratings_complete"], false);
    assert_eq!(cov["read_unrated_complete"], true);
    assert_eq!(cov["upcoming_complete"], false);

    // Reader B sees only their own library, and the shared identity does not
    // leak A's counts or ratings.
    let (status, b) = send(&state, get(path, &token_b, &csrf_b)).await;
    assert_eq!(status, StatusCode::OK, "{b:?}");
    let cov_b = &b["coverage"];
    assert_eq!(cov_b["rated_issues_total"], 0, "{cov_b:?}");
    assert_eq!(cov_b["rated_issues_with_creator_metadata"], 0, "{cov_b:?}");
    assert_eq!(cov_b["read_unrated_issues_total"], 0, "{cov_b:?}");
    assert_eq!(cov_b["unread_issues_total"], 1, "{cov_b:?}");
    assert_eq!(cov_b["unread_issues_with_creator_metadata"], 1, "{cov_b:?}");
}

/// #8356: on a 1,000-series library the summaries response transfers only the
/// compact per-key statistics, not the whole hydrated library, so wire bytes
/// stay under the 100 KB per-action budget (#7614 R8). Non-TLS local test
/// sockets report zero bytes (zero is not proof); the TLS measurement is taken
/// in production after deploy.
#[tokio::test]
async fn summaries_read_stays_under_byte_budget_on_thousand_series_library() {
    const SNAPSHOT_BYTE_BUDGET: u64 = 100_000;
    let (state, token, csrf, user_id, _guard) = setup_user("crv2-bytes").await;
    let conn = state.pool.get().await.unwrap();

    // 1,000 series x 10 issues (10,000 issues) owned by the reader.
    conn.execute(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
         SELECT n, $1, 'Series ' || n, 5, n, 'active', NOW() FROM generate_series(1, 1000) n",
        &[&user_id],
    )
    .await
    .unwrap();
    conn.batch_execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         SELECT n * 10 + p, n, p::text,
                CASE WHEN p <= 6 THEN 'read' ELSE 'unread' END, NOW(), p
         FROM generate_series(1, 1000) n, generate_series(0, 9) p",
    )
    .await
    .unwrap();

    // One credited creator spread across the library, rated on half of them.
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine','issue','cv-bytes-100',$1,NOW(),NOW()) RETURNING id",
            &[&json!({"creator_credits":[{"id":100,"name":"Bytes Writer","role":"writer"}]} )],
        )
        .await
        .unwrap()
        .get(0);
    for thread in 1..=50i32 {
        let issue_id = thread * 10 + 1;
        conn.execute(
            "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at)
             VALUES ($1, $2, 'confirmed', NOW(), NOW())",
            &[&issue_id, &identity],
        )
        .await
        .unwrap();
        if thread % 2 == 0 {
            rate(&conn, user_id, thread, issue_id, 4.0).await;
        }
    }

    let request = Request::builder()
        .method("GET")
        .uri("/api/v2/creators/summaries?keys=creator:100")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf.clone())
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap();

    let (response, bytes) = measure(router(state.clone()).oneshot(request)).await;
    let response = response.expect("summaries request should not fail at the transport layer");
    assert_eq!(response.status(), StatusCode::OK, "summaries request failed");
    let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let summary = &body["summaries"]["creator:100"];
    assert_eq!(summary["ratings_count"], 25, "{body:?}");
    assert_eq!(summary["average_rating"], 4.0, "{body:?}");
    assert!(summary["read_unrated_count"].as_i64().unwrap() > 0, "{body:?}");
    assert!(summary["upcoming_count"].as_i64().unwrap() > 0, "{body:?}");
    assert!(
        bytes <= SNAPSHOT_BYTE_BUDGET,
        "summaries transferred {bytes} bytes, over the {SNAPSHOT_BYTE_BUDGET} byte budget"
    );
}
