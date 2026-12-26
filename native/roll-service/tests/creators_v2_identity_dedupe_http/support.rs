//! Fixture setup for the `creators_v2_identity_dedupe_http` suite family,
//! split out so each independent test binary stays under the 500-line cap.

#![allow(dead_code)] // helpers are shared by independent test binaries

use super::*;

pub(super) async fn setup_user(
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

pub(super) async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
}

pub(super) async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub(super) fn get(path: &str, token: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap()
}

pub(super) async fn ok(state: &Arc<AppState>, path: &str, token: &str, csrf: &str) -> Value {
    let (status, body) = send(state, get(path, token, csrf)).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body:?}");
    body
}

pub(super) async fn detail(state: &Arc<AppState>, token: &str, csrf: &str) -> Value {
    ok(
        state,
        &format!("/api/v2/creators/{CREATOR_KEY}"),
        token,
        csrf,
    )
    .await
}

pub(super) async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one(
        "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id, \
         manual_creator_credits) VALUES ($1, 0, 1, 'active', $2, '[]'::jsonb) RETURNING id",
        &[&title, &user_id],
    )
    .await
    .unwrap()
    .get(0)
}

pub(super) async fn issue(conn: &Conn, thread_id: i32, number: &str) -> i32 {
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
pub(super) async fn unread_issue(conn: &Conn, thread_id: i32, number: &str) -> i32 {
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
pub(super) async fn catalog_issue(conn: &Conn, identity_id: i32) -> i64 {
    conn.query_one(
        "INSERT INTO catalog_issues (canonical_external_identity_id, created_at, updated_at) \
         VALUES ($1, NOW(), NOW()) RETURNING id",
        &[&identity_id],
    )
    .await
    .unwrap()
    .get(0)
}

pub(super) async fn link_catalog(conn: &Conn, issue_id: i32, catalog_issue_id: i64) {
    conn.execute(
        "UPDATE issues SET catalog_issue_id = $1 WHERE id = $2",
        &[&catalog_issue_id, &issue_id],
    )
    .await
    .unwrap();
}

/// Stable numeric ComicVine id for a readable fixture label. The typed
/// ComicVine tables are keyed by the numeric provider id (#7577), so fixtures
/// keep their descriptive labels but insert ids production could hold.
pub(super) fn comicvine_external_id(label: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in label.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash % 9_000_000_000 + 1_000_000_000).to_string()
}

/// One ComicVine issue identity credited to the same writer in every copy.
pub(super) async fn identity(conn: &Conn, external_id: &str) -> i32 {
    let credits = json!([{"id": 42534, "name": "Todd Dezago", "role": "writer"}]);
    identity_with_credits(conn, external_id, credits).await
}

pub(super) async fn identity_with_credits(conn: &Conn, external_id: &str, credits: Value) -> i32 {
    let external_id = comicvine_external_id(external_id);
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

pub(super) async fn series_identity(conn: &Conn, external_id: &str) -> i32 {
    let external_id = comicvine_external_id(external_id);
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

/// Series-level identity with a creator credit: it keeps a thread on the
/// creator's page without claiming a comic identity. Creator credits are read
/// from the typed ComicVine tables (#7579), so the credit is seeded there for
/// this identity; the archived JSON carries the same shape.
pub(super) async fn series_identity_with_credits(conn: &Conn, external_id: &str) -> i32 {
    let external_id = comicvine_external_id(external_id);
    let credits = json!([{"id": 42534, "name": "Todd Dezago", "role": "writer"}]);
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
             (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &json!({"creator_credits": credits})],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO comicvine_entities (kind, comicvine_id, name) \
         VALUES ('person', 42534, 'Todd Dezago') \
         ON CONFLICT (kind, comicvine_id) DO NOTHING",
        &[],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO comicvine_issue_entities \
         (issue_external_identity_id, kind, comicvine_id, role, ordinal) \
         VALUES ($1, 'person', 42534, 'writer', 1) ON CONFLICT DO NOTHING",
        &[&identity],
    )
    .await
    .unwrap();
    identity
}

pub(super) async fn map_identity(conn: &Conn, issue_id: i32, identity_id: i32) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) \
         VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity_id],
    )
    .await
    .unwrap();
}

pub(super) async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', NOW(), $1, $2, $3, $4)",
        &[&thread_id, &issue_id, &rating, &user_id],
    )
    .await
    .unwrap();
}

pub(super) fn issue_ids(body: &Value, key: &str) -> Vec<i64> {
    body[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["issue_id"].as_i64().unwrap())
        .collect()
}
