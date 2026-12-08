#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression coverage for #5434 partial series mapping:
//! title punctuation tolerance (#6344).
//! Drives the mounted router against the canonical disposable PostgreSQL
//! schema with a synthetic volume roster; hard-fails without
//! `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PREVIEW_URI: &str = "/api/v2/seriesMappings:preview";
const COMMIT_URI: &str = "/api/v2/series-mapping-commits";

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    thread_id: i32,
    issue_ids: Vec<i32>,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

/// Create an authenticated test reader directly with a minted access token.
async fn create_reader(state: &Arc<AppState>, label: &str) -> (String, String, i32) {
    let username = format!("{label}-{}-{}", std::process::id(), unique_suffix());
    let connection = state.pool.get().await.unwrap();
    connection
        .execute(
            "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
            &[&username],
        )
        .await
        .unwrap();
    let user_id: i32 = connection
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key =
        jsonwebtoken::EncodingKey::from_secret(test_support::TEST_JWT_SECRET.as_bytes()).unwrap();
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({
            "sub": username,
            "jti": format!("jti-{}", unique_suffix()),
            "type": "access",
            "exp": now + 3600
        }),
        &key,
    )
    .unwrap();
    (token, format!("csrf-{}", unique_suffix()), user_id)
}

/// Seed a thread whose issues carry reader-chosen labels (#5434 fixtures).
async fn seed_thread(
    state: &Arc<AppState>,
    user_id: i32,
    title: &str,
    numbers: &[&str],
) -> (i32, Vec<i32>) {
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
    let mut issue_ids = Vec::with_capacity(numbers.len());
    for (index, number) in numbers.iter().enumerate() {
        let label = (*number).to_string();
        let position = index as i32 + 1;
        let issue_id: i32 = connection
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, $2, $3, 'unread', NOW()) RETURNING id",
                &[&thread_id, &label, &position],
            )
            .await
            .unwrap()
            .get(0);
        issue_ids.push(issue_id);
    }
    (thread_id, issue_ids)
}

async fn setup(label: &str, thread_title: &str, numbers: &[&str]) -> Ctx {
    let state = test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let (token, csrf, user_id) = create_reader(&state, label).await;
    let (thread_id, issue_ids) = seed_thread(&state, user_id, thread_title, numbers).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        thread_id,
        issue_ids,
        _guard: guard,
    }
}

fn volume_fixture(external_id: &str, name: &str, issue_count: i32) -> Value {
    json!({
        "id": external_id,
        "name": name,
        "publisher": {"name": "DC Comics"},
        "start_year": 1980,
        "count_of_issues": issue_count,
        "site_detail_url": format!("https://comicvine.gamespot.com/volume/{external_id}/"),
        "image": null,
    })
}

/// Roster entries with distinct ids and covers for persistence asserts.
fn roster_fixture(external_id: &str, entries: &[(&str, i64)]) -> Vec<Value> {
    entries
        .iter()
        .map(|(number, provider_id)| {
            json!({
                "issue_id": provider_id,
                "issue_number": number,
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
                    "issue_number": number,
                    "image": {"medium_url": format!("https://comicvine.example/{external_id}/{number}.jpg")},
                },
            })
        })
        .collect()
}

async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .body(Body::from(body.to_string()))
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
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// POST the Queue bootstrap preview exactly as `useQueueSeriesMapping` does.
async fn preview(ctx: &Ctx, external_id: &str) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        PREVIEW_URI,
        json!({
            "origin_issue_id": ctx.issue_ids[0],
            "provider": "comicvine",
            "provider_series_external_id": external_id,
            "scope_mode": "queue_thread_bootstrap",
        }),
    )
    .await
}

async fn commit(
    ctx: &Ctx,
    preview_token: &str,
    key: &str,
    approved: Vec<String>,
) -> (StatusCode, Value) {
    post_json(
        &ctx.state,
        &ctx.token,
        &ctx.csrf,
        COMMIT_URI,
        json!({
            "preview_token": preview_token,
            "idempotency_key": key,
            "approved_row_ids": approved,
        }),
    )
    .await
}

fn default_selected_row_ids(body: &Value) -> Vec<String> {
    body["rows"]
        .as_array()
        .expect("preview rows")
        .iter()
        .filter(|row| row["default_selected"] == json!(true))
        .map(|row| row["row_id"].as_str().expect("row id").to_owned())
        .collect()
}

fn confirmed_ids(body: &Value) -> Vec<i32> {
    let mut ids: Vec<i32> = body["confirmed_issue_ids"]
        .as_array()
        .expect("confirmed ids")
        .iter()
        .map(|value| value.as_i64().expect("issue id") as i32)
        .collect();
    ids.sort_unstable();
    ids
}

async fn confirmed_count(state: &Arc<AppState>, thread_id: i32) -> i64 {
    state.pool.get().await.unwrap().query_one(
        "SELECT count(*) FROM issues i
         JOIN issue_external_identity_mappings m ON m.issue_id = i.id AND m.status = 'confirmed'
         WHERE i.thread_id = $1",
        &[&thread_id],
    ).await.unwrap().get(0)
}

/// Verify the committed identities, covers, selected series and unchanged local state.
async fn assert_committed_roster(ctx: &Ctx, volume: &str, title: &str, numbers: &[&str]) {
    let connection = ctx.state.pool.get().await.unwrap();
    let actual_title: String = connection
        .query_one("SELECT title FROM threads WHERE id = $1", &[&ctx.thread_id])
        .await.unwrap().get(0);
    assert_eq!(actual_title, title, "the reader's thread title is never rewritten");
    let rows = connection.query(
        "SELECT i.issue_number, e.external_id, e.metadata_json->'image'->>'medium_url'
         FROM issues i
         JOIN issue_external_identity_mappings m ON m.issue_id = i.id AND m.status = 'confirmed'
         JOIN external_identities e ON e.id = m.external_identity_id
         WHERE i.thread_id = $1 ORDER BY i.position",
        &[&ctx.thread_id],
    ).await.unwrap();
    let actual: Vec<(String, String, String)> = rows.iter()
        .map(|row| (row.get(0), row.get(1), row.get(2))).collect();
    let expected: Vec<(String, String, String)> = numbers.iter().map(|number| (
        (*number).to_owned(),
        format!("{volume}-issue-{number}"),
        format!("https://comicvine.example/{volume}/{number}.jpg"),
    )).collect();
    assert_eq!(actual, expected, "provider IDs and covers persist for every approved row");
    let series_link: bool = connection.query_one(
        "SELECT EXISTS (
             SELECT 1 FROM thread_external_series_mappings tsm
             JOIN external_identities e ON e.id = tsm.external_identity_id
             WHERE tsm.thread_id = $1 AND tsm.status = 'confirmed'
               AND e.entity_type = 'series' AND e.external_id = $2
         )",
        &[&ctx.thread_id, &volume],
    ).await.unwrap().get(0);
    assert!(series_link, "the selected series identity is saved");
    let unread: i64 = connection.query_one(
        "SELECT count(*) FROM issues WHERE thread_id = $1 AND status = 'unread'",
        &[&ctx.thread_id],
    ).await.unwrap().get(0);
    assert_eq!(unread, numbers.len() as i64, "reading state and order stay untouched");
}

#[tokio::test]
async fn punctuation_variant_title_previews_commits_and_keeps_thread_title() {
    let ctx = setup("xmen-punct", "X-Men — Legacy", &["1", "2", "3"]).await;
    let volume = "4050-5434-xmen-legacy";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "X-Men: Legacy", 3),
        roster_fixture(volume, &[("1", 601_001), ("2", 601_002), ("3", 601_003)]),
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_exact_match",
        "{body}"
    );
    assert_eq!(body["counts"]["safe_exact_match"], json!(3), "{body}");
    let preview_token = body["preview_token"].as_str().expect("token").to_string();
    let approved = default_selected_row_ids(&body);
    assert_eq!(approved.len(), 3, "{body}");

    let (status, committed) = commit(&ctx, &preview_token, "a39-punctuation", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    let connection = ctx.state.pool.get().await.unwrap();
    let title: String = connection
        .query_one("SELECT title FROM threads WHERE id = $1", &[&ctx.thread_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        title, "X-Men — Legacy",
        "the reader's thread title is never rewritten"
    );
    let series_link: bool = connection
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM thread_external_series_mappings tsm
                JOIN external_identities e ON e.id = tsm.external_identity_id
                WHERE tsm.thread_id = $1 AND tsm.status = 'confirmed'
                  AND e.entity_type = 'series' AND e.external_id = $2
             )",
            &[&ctx.thread_id, &volume],
        )
        .await
        .unwrap()
        .get(0);
    assert!(series_link, "the selected series identity is saved");
    let unread: i64 = connection
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1 AND status = 'unread'",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(unread, 3, "reading state and order stay untouched");
    test_support::clear_test_volume_roster(volume);
}

/// Criterion: a deliberately different local alias plus an explicitly selected
/// volume does not silently confirm a low-confidence automatic result, yet the
/// explicit selection commits only that volume's verified rows without
/// renaming the thread.
#[tokio::test]
async fn deliberate_alias_does_not_silently_confirm_but_explicit_selection_commits() {
    let ctx = setup("xmen-alias", "Uncanny X-Men", &["1", "2", "3"]).await;
    let volume = "4050-6344-uncanny-xmen";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "X-Men: Legacy", 3),
        roster_fixture(volume, &[("1", 701_001), ("2", 701_002), ("3", 701_003)]),
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{body}"
    );
    assert!(
        body["preview_token"].is_string(),
        "a token must be issued on mismatch: {body}"
    );
    assert_eq!(body["counts"]["safe_exact_match"], json!(3), "{body}");
    let rows = body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 3, "{body}");
    // No row is pre-selected: the mismatch is evidence to explain, not a silent
    // confirmation.
    assert!(
        rows.iter()
            .all(|row| row["default_selected"] == json!(false)),
        "no row may be default-selected on a mismatched title: {body}"
    );
    let preview_token = body["preview_token"].as_str().expect("token").to_string();

    // The reader explicitly selects every verified row.
    let approved: Vec<String> = rows
        .iter()
        .map(|row| row["row_id"].as_str().expect("row id").to_owned())
        .collect();
    assert_eq!(approved.len(), 3, "{body}");

    let (status, committed) =
        commit(&ctx, &preview_token, "explicit-alias-selection", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    // The thread title is never renamed.
    let connection = ctx.state.pool.get().await.unwrap();
    let title: String = connection
        .query_one("SELECT title FROM threads WHERE id = $1", &[&ctx.thread_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        title, "Uncanny X-Men",
        "the reader's thread title is never renamed"
    );
    let series_link: bool = connection
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM thread_external_series_mappings tsm
                JOIN external_identities e ON e.id = tsm.external_identity_id
                WHERE tsm.thread_id = $1 AND tsm.status = 'confirmed'
                  AND e.entity_type = 'series' AND e.external_id = $2
             )",
            &[&ctx.thread_id, &volume],
        )
        .await
        .unwrap()
        .get(0);
    assert!(series_link, "the selected series identity is saved");
    let unread: i64 = connection
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1 AND status = 'unread'",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(unread, 3, "reading state and order stay untouched");
    test_support::clear_test_volume_roster(volume);
}

/// Criterion: two same-numbered issues in different volumes never auto-merge.
/// With a mismatched title no row is pre-selected, so nothing is automatically
/// confirmed or merged; each explicitly selected issue commits to its own
/// provider identity.
#[tokio::test]
async fn mismatched_title_never_auto_confirms_or_merges_issues() {
    let ctx = setup("mystery-alias", "Mystery Alias", &["1", "2"]).await;
    let volume = "4050-6344-mystery";
    test_support::install_test_volume_roster(
        volume,
        volume_fixture(volume, "Other Series", 2),
        roster_fixture(volume, &[("1", 801_001), ("2", 801_002)]),
    );

    let (status, body) = preview(&ctx, volume).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(
        body["scope"]["basis"], "queue_thread_bootstrap_volume_identity_mismatch",
        "{body}"
    );
    let rows = body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2, "{body}");
    assert!(
        rows.iter()
            .all(|row| row["default_selected"] == json!(false)),
        "no row is pre-selected on a mismatched title: {body}"
    );
    assert_eq!(body["counts"]["safe_exact_match"], json!(2), "{body}");
    let preview_token = body["preview_token"].as_str().expect("token").to_string();

    let approved: Vec<String> = rows
        .iter()
        .map(|row| row["row_id"].as_str().expect("row id").to_owned())
        .collect();

    let (status, committed) =
        commit(&ctx, &preview_token, "explicit-mystery-selection", approved).await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    let mut expected = ctx.issue_ids.clone();
    expected.sort_unstable();
    assert_eq!(confirmed_ids(&committed), expected, "{committed}");

    // Each issue maps to its own provider external_id: none are merged.
    let connection = ctx.state.pool.get().await.unwrap();
    let title: String = connection
        .query_one("SELECT title FROM threads WHERE id = $1", &[&ctx.thread_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        title, "Mystery Alias",
        "the reader's thread title is never renamed"
    );
    let mut external_ids: Vec<String> = connection
        .query(
            "SELECT e.external_id
             FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'
             ORDER BY i.issue_number",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    external_ids.sort_unstable();
    assert_eq!(
        external_ids,
        vec![
            "4050-6344-mystery-issue-1".to_owned(),
            "4050-6344-mystery-issue-2".to_owned()
        ],
        "each issue keeps its own provider identity; none are merged"
    );
    test_support::clear_test_volume_roster(volume);
}
