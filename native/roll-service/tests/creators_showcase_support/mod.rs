#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Shared harness for the PostgreSQL-backed creator-showcase HTTP suites
//! (#6513, extended to 2x64/128 by #7224): `creators_showcase_http.rs`
//! (authentication, the two-scene bound, ranked membership, summary parity,
//! reader isolation) and `creators_showcase_scenes_http.rs`
//! (cover dedupe, all-unrated fallback, partial coverage, insufficient
//! sample, ties).
//!
//! Every test binary that drives `GET /api/v2/creators/showcase` with a real
//! reader needs the same authenticated session, request builders and seeded
//! thread/issue rows, so those helpers live here once instead of being
//! duplicated per file. `#[allow(dead_code)]` on the `mod` declaration in each
//! consumer keeps the items a particular binary does not exercise quiet.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database, used
//! for the authenticated user) and hard-fails without it.

use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

mod analyze;
pub use analyze::analyze_showcase_fixture;

/// `(state, bearer token, csrf token, user id, reset guard)`.
pub type Session = (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
);

pub fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub async fn setup_user(prefix: &str) -> Session {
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
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

pub async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
}

pub async fn register_extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    register_user(state, &username).await
}

pub async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Like [`send`], but keeps the response headers so cache and validator
/// assertions can read `Cache-Control`, `Vary` and `ETag`.
pub async fn send_with_headers(
    state: &Arc<AppState>,
    request: Request<Body>,
) -> (StatusCode, HeaderMap, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub fn authed(
    method: &str,
    path: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> Request<Body> {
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

pub type Conn = deadpool_postgres::Object;

async fn insert_manual_credits(conn: &Conn, thread_id: i32, manual: &Value) {
    let Some(items) = manual.as_array() else {
        return;
    };
    let mut position: i32 = 0;
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let Some(name) = object.get("name").and_then(Value::as_str) else {
            continue;
        };
        let roles: Vec<Option<String>> = match object.get("roles").and_then(Value::as_array) {
            Some(roles) if !roles.is_empty() => roles
                .iter()
                .map(|role| role.as_str().map(str::to_owned))
                .collect(),
            _ => vec![None],
        };
        for role in roles {
            conn.execute(
                "INSERT INTO thread_manual_credits \
                 (thread_id, name, role, person_comicvine_id, \"position\") \
                 VALUES ($1, $2, $3, NULL, $4)",
                &[&thread_id, &name.to_owned(), &role, &position],
            )
            .await
            .unwrap();
            position += 1;
        }
    }
}

pub async fn thread(conn: &Conn, user_id: i32, title: &str, manual: Option<Value>) -> i32 {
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
    insert_manual_credits(conn, id, &manual).await;
    id
}

pub async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         VALUES ($1, $2, $3, NOW(), $4) RETURNING id",
        &[&thread_id, &number, &status, &position],
    )
    .await
    .unwrap()
    .get(0)
}

/// Stable numeric ComicVine id for a readable fixture label. The typed
/// ComicVine tables are keyed by the numeric provider id (#7577), so fixtures
/// keep their descriptive labels but insert ids production could hold.
fn comicvine_external_id(label: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in label.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash % 9_000_000_000 + 1_000_000_000).to_string()
}

pub async fn credit_identity(conn: &Conn, issue_id: i32, external_id: &str, credits: Value) {
    let external_id = comicvine_external_id(external_id);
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

pub async fn credit_identity_with_cover(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    credits: Value,
    cover_url: &str,
) {
    let external_id = comicvine_external_id(external_id);
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[
                &external_id,
                &json!({"creator_credits": credits, "cover_image_url": cover_url}),
            ],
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

pub async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', NOW(), $1, $2, $3, $4)",
        &[&thread_id, &issue_id, &rating, &user_id],
    )
    .await
    .unwrap();
}

/// A rating already undone by a snapshot (#7223 acceptance): the event
/// carries `undone_by_snapshot_id` in the typed column and context, so no
/// effective rating survives and a stale rate can never re-enter a population.
pub async fn rate_undone(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id, context, \
         undone_by_snapshot_id) VALUES ('rate', NOW(), $1, $2, $3, $4, $5::text::json, 1)",
        &[
            &thread_id,
            &issue_id,
            &rating,
            &user_id,
            &json!({"undone_by_snapshot_id": 1}).to_string(),
        ],
    )
    .await
    .unwrap();
}

pub fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    authed("GET", path, token, csrf, None)
}

pub fn writer(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name, "role": "writer"})
}

/// One rated headline series: a thread with one read issue per rating, each
/// credited to `creator_id`, carrying that personal rating and its own stored
/// cover (ranked scenes show only issues with usable art, #6864).
pub async fn seed_rated_series(
    conn: &Conn,
    user_id: i32,
    title: &str,
    creator_id: i64,
    creator_name: &str,
    ratings: &[f64],
) {
    let thread_id = thread(conn, user_id, title, None).await;
    for (index, rating) in ratings.iter().enumerate() {
        let issue_id = issue(
            conn,
            thread_id,
            &(index + 1).to_string(),
            index as i32 + 1,
            "read",
        )
        .await;
        credit_identity_with_cover(
            conn,
            issue_id,
            &format!("cv-{title}-{}", index + 1),
            json!([writer(creator_id, creator_name)]),
            &fixture_cover_url(&format!("{title}-{}.jpg", index + 1)),
        )
        .await;
        rate(conn, user_id, thread_id, issue_id, *rating).await;
    }
}

/// Store a valid URL while keeping the original series title and distinct art.
pub fn fixture_cover_url(filename: &str) -> String {
    let mut cover = url::Url::parse("https://img/").expect("fixture cover origin");
    cover
        .path_segments_mut()
        .expect("fixture origin supports path segments")
        .push(filename);
    cover.to_string()
}

/// Like [`seed_rated_series`], but every issue stores the same cover URL.
pub async fn seed_cover_series(
    conn: &Conn,
    user_id: i32,
    title: &str,
    creator_id: i64,
    creator_name: &str,
    ratings: &[f64],
    cover_url: &str,
) {
    let thread_id = thread(conn, user_id, title, None).await;
    for (index, rating) in ratings.iter().enumerate() {
        let issue_id = issue(
            conn,
            thread_id,
            &(index + 1).to_string(),
            index as i32 + 1,
            "read",
        )
        .await;
        credit_identity_with_cover(
            conn,
            issue_id,
            &format!("cv-{title}-{index}-cover", index = index + 1),
            json!([writer(creator_id, creator_name)]),
            cover_url,
        )
        .await;
        rate(conn, user_id, thread_id, issue_id, *rating).await;
    }
}

/// One issue of a seeded thread: its number, credit payload, optional stored
/// cover and optional personal rating (#7223 fixture seeding).
pub struct SeedIssue {
    pub number: String,
    pub credits: Value,
    pub cover: Option<String>,
    pub rating: Option<f64>,
}

/// Seed one thread with per-issue credits, optional stored covers and
/// optional personal ratings. Returns the issue ids in insertion order.
pub async fn seed_thread_issues(
    conn: &Conn,
    user_id: i32,
    title: &str,
    issues: &[SeedIssue],
) -> Vec<i64> {
    let thread_id = thread(conn, user_id, title, None).await;
    let mut ids: Vec<i64> = Vec::new();
    for (index, seed) in issues.iter().enumerate() {
        let issue_id = issue(conn, thread_id, &seed.number, index as i32 + 1, "read").await;
        let external_id = format!("cv-{title}-{}", index + 1);
        match seed.cover.as_deref() {
            Some(cover) => {
                credit_identity_with_cover(
                    conn,
                    issue_id,
                    &external_id,
                    seed.credits.clone(),
                    cover,
                )
                .await;
            }
            None => credit_identity(conn, issue_id, &external_id, seed.credits.clone()).await,
        }
        if let Some(rating) = seed.rating {
            rate(conn, user_id, thread_id, issue_id, rating).await;
        }
        ids.push(i64::from(issue_id));
    }
    ids
}

/// Parity library: creator 100 has six headline ratings averaging 4.5, creator
/// 200 has six at 4.5, and creator 300 has a single unrated issue that only
/// the unranked mixed fallback may carry. Both ranked creators meet the
/// six-rated-issue exhibition floor (#7223).
pub async fn seed_showcase(conn: &Conn, user_id: i32) {
    seed_rated_series(
        conn,
        user_id,
        "Series A",
        100,
        "Writer One",
        &[5.0, 5.0, 4.5, 4.5, 4.0, 4.0],
    )
    .await;
    seed_rated_series(
        conn,
        user_id,
        "Series B",
        200,
        "Writer Two",
        &[4.5, 4.5, 4.5, 4.5, 4.5, 4.5],
    )
    .await;
    let thread_c = thread(conn, user_id, "Series C", None).await;
    let c1 = issue(conn, thread_c, "1", 1, "read").await;
    credit_identity(conn, c1, "cv-c1", json!([writer(300, "Writer Three")])).await;
    // C#1 is read but unrated: no rate event.
}

/// Scene creator keys in response order. The order is a seeded shuffle
/// (#6867), so callers that do not pin a seed should compare sorted keys.
pub fn scene_keys(body: &Value) -> Vec<String> {
    body["scenes"]
        .as_array()
        .expect("scenes array")
        .iter()
        .map(|scene| scene["canonical_creator_key"].as_str().unwrap().to_owned())
        .collect()
}

/// Sorted scene creator keys, independent of the shuffle seed.
pub fn sorted_scene_keys(body: &Value) -> Vec<String> {
    let mut keys = scene_keys(body);
    keys.sort();
    keys
}

/// Issue ids of one scene, in wire order.
pub fn issue_ids(scene: &Value) -> Vec<i64> {
    scene["issues"]
        .as_array()
        .expect("issues array")
        .iter()
        .map(|issue| issue["issue_id"].as_i64().unwrap())
        .collect()
}

/// The scene for `key`; panics when that creator has no scene on this page.
pub fn scene_for<'a>(body: &'a Value, key: &str) -> &'a Value {
    body["scenes"]
        .as_array()
        .expect("scenes array")
        .iter()
        .find(|scene| scene["canonical_creator_key"] == key)
        .unwrap_or_else(|| panic!("no scene for {key}: {body:?}"))
}

/// Every page of the showcase for `seed`, following `next_page_token` until
/// it runs out (bounded so a paging bug fails instead of looping forever).
pub async fn showcase_pages(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    seed: u32,
) -> Vec<Value> {
    analyze_showcase_fixture().await;
    let mut pages: Vec<Value> = Vec::new();
    let mut path = format!("/api/v2/creators/showcase?seed={seed}");
    let deadline = std::time::Instant::now() + test_support::HANG_GUARD_TIMEOUT;
    loop {
        let (status, body) = send(state, get(&path, token, csrf)).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(body["seed"], seed, "{body:?}");
        let next = body["next_page_token"].as_str().map(str::to_owned);
        pages.push(body);
        match next {
            Some(token) => path = format!("/api/v2/creators/showcase?page_token={token}"),
            None => return pages,
        }
        assert!(
            std::time::Instant::now() < deadline,
            "showcase paging did not end for seed {seed} within {:?}",
            test_support::HANG_GUARD_TIMEOUT
        );
    }
}
