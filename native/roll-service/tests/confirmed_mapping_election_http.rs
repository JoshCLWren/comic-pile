#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Every cover and detail view elects the same confirmed mapping (#6521).
//!
//! Two readers own the same edition. Each copy holds two confirmed ComicVine
//! mappings with equal confidence, and the higher identity id is the newer
//! row. Views that broke the tie on `updated_at` used to show that edition's
//! cover while detail showed the other one. A third reader, without the book,
//! must see none of it. Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

mod series_mapping_support;

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use series_mapping_support as support;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static OFFER_KEY: AtomicUsize = AtomicUsize::new(0);

struct Reader {
    token: String,
    csrf: String,
    thread_id: i32,
    issue_id: i32,
}

async fn reader(state: &Arc<AppState>, label: &str, title: &str) -> Reader {
    let (token, csrf, user_id) = support::create_reader(state, label).await;
    let (thread_id, issues) = support::seed_series(state, user_id, title, &["1"]).await;
    Reader {
        token,
        csrf,
        thread_id,
        issue_id: issues[0],
    }
}

async fn send(
    state: &Arc<AppState>,
    reader: &Reader,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf))
        .header(header::CONTENT_TYPE, "application/json");
    let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
    let response = router(state.clone())
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 512 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn identity(state: &Arc<AppState>, external_id: u128, cover: &str) -> i32 {
    let metadata = json!({
        "issue_number": "1",
        "name": cover,
        "volume": {"id": 4050, "name": "Election Edition"},
        "image": {"original_url": cover},
        "creator_credits": [{"id": 6521, "name": "Election Writer", "role": "writer"}]
    });
    let connection = state.pool.get().await.unwrap();
    connection
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json,
                                              created_at, updated_at)
             VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id.to_string(), &metadata],
        )
        .await
        .unwrap()
        .get(0)
}

async fn confirm(state: &Arc<AppState>, issue_id: i32, identity_id: i32, age_days: i32) {
    let connection = state.pool.get().await.unwrap();
    connection
        .execute(
            "INSERT INTO issue_external_identity_mappings
                (issue_id, external_identity_id, status, evidence_source, confidence,
                 created_at, updated_at)
             VALUES ($1, $2, 'confirmed', 'manual', 0.9, NOW(),
                     NOW() - make_interval(days => $3))",
            &[&issue_id, &identity_id, &age_days],
        )
        .await
        .unwrap();
}

async fn make_rollable(state: &Arc<AppState>, thread_id: i32, issue_id: i32) {
    let connection = state.pool.get().await.unwrap();
    connection
        .execute(
            "UPDATE threads SET issues_remaining = 1, total_issues = 1,
                    next_unread_issue_id = $2, reading_progress = 'unread'
             WHERE id = $1",
            &[&thread_id, &issue_id],
        )
        .await
        .unwrap();
}

/// The cover each view shows this reader for their copy, by view name.
async fn covers(state: &Arc<AppState>, owner: &Reader, title: &str) -> Vec<(&'static str, Value)> {
    let issue = owner.issue_id;
    let (status, detail) = send(
        state,
        owner,
        "GET",
        &format!("/api/v2/issues/{issue}/comicvine"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let (status, cards) = send(
        state,
        owner,
        "POST",
        "/api/v2/issues/cards",
        Some(json!({"issue_ids": [issue]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cards}");
    let (status, queue) = send(state, owner, "GET", "/api/v2/threads", None).await;
    assert_eq!(status, StatusCode::OK, "{queue}");
    let row = queue["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["id"] == owner.thread_id)
        .expect("owned thread in queue");
    let (status, summary) = send(
        state,
        owner,
        "POST",
        "/api/v2/threads:batchGet",
        Some(json!({"thread_ids": [owner.thread_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    let query = title.replace(' ', "%20");
    let (status, candidates) = send(
        state,
        owner,
        "GET",
        &format!("/api/v2/reading-lists/issue-candidates?q={query}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{candidates}");
    let offer_key = format!(
        "elect-{}-{}",
        owner.thread_id,
        OFFER_KEY.fetch_add(1, Ordering::Relaxed)
    );
    let (status, roll) = send(
        state,
        owner,
        "POST",
        "/api/v2/roll/offer",
        Some(json!({"snoozed_thread_ids": [], "idempotency_key": offer_key})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    assert_eq!(roll["thread_id"], owner.thread_id, "roll picked the owned thread: {roll}");
    let (status, showcase) =
        send(state, owner, "GET", "/api/v2/creators/showcase", None).await;
    assert_eq!(status, StatusCode::OK, "{showcase}");
    let shown = showcase["fallback"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shown| shown["issue_id"] == issue)
        .unwrap_or_else(|| panic!("owned issue in showcase: {showcase}"));
    vec![
        ("showcase", shown["cover_url"].clone()),
        ("detail", detail["image_url"].clone()),
        ("card", cards["items"][0]["cover_image_url"].clone()),
        ("queue", row["series_cover_image_url"].clone()),
        (
            "summary",
            summary["threads"][0]["series_cover_image_url"].clone(),
        ),
        ("candidates", candidates[0]["cover_image_url"].clone()),
        ("roll_result", roll["result_view"]["cover_url"].clone()),
    ]
}

/// The ComicVine issue id that the identity view names for this copy.
async fn elected_external_id(state: &Arc<AppState>, owner: &Reader) -> Value {
    let path = format!("/api/v2/comicvine/issues/{}/identity", owner.issue_id);
    let (status, identity) = send(state, owner, "GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{identity}");
    identity["comicvine_issue_id"].clone()
}

#[tokio::test]
async fn readers_of_one_edition_see_one_mapping_in_every_view() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = support::unique_suffix() % 1_000_000_000;
    let title = format!("Election Edition {suffix}");
    let first = reader(&state, "elect-a", &title).await;
    let second = reader(&state, "elect-b", &title).await;
    let outsider = reader(&state, "elect-c", "Unrelated Run").await;
    for owner in [&first, &second] {
        make_rollable(&state, owner.thread_id, owner.issue_id).await;
    }

    let low_cover = "https://cv.example/low-id.jpg";
    let high_cover = "https://cv.example/high-id.jpg";
    let low = identity(&state, suffix * 10 + 1, low_cover).await;
    let high = identity(&state, suffix * 10 + 2, high_cover).await;
    for owner in [&first, &second] {
        // The higher id is both the earlier mapping row and the newer update.
        confirm(&state, owner.issue_id, high, 0).await;
        confirm(&state, owner.issue_id, low, 5).await;
    }

    for owner in [&first, &second] {
        for (view, cover) in covers(&state, owner, &title).await {
            assert_eq!(cover, low_cover, "{view} at equal confidence");
        }
        let expected = json!((suffix * 10 + 1).to_string());
        assert_eq!(elected_external_id(&state, owner).await, expected);
    }

    // Confidence still outranks the id tie-break, in every view alike.
    let connection = state.pool.get().await.unwrap();
    connection
        .execute(
            "UPDATE issue_external_identity_mappings SET confidence = 0.95
             WHERE external_identity_id = $1",
            &[&high],
        )
        .await
        .unwrap();
    drop(connection);
    for owner in [&first, &second] {
        for (view, cover) in covers(&state, owner, &title).await {
            assert_eq!(cover, high_cover, "{view} at higher confidence");
        }
        let expected = json!((suffix * 10 + 2).to_string());
        assert_eq!(elected_external_id(&state, owner).await, expected);
    }

    // A reader without the book learns nothing about either copy.
    let issue = first.issue_id;
    let path = format!("/api/v2/issues/{issue}/comicvine");
    let (status, body) = send(&state, &outsider, "GET", &path, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, cards) = send(
        &state,
        &outsider,
        "POST",
        "/api/v2/issues/cards",
        Some(json!({"issue_ids": [issue]})),
    )
    .await;
    assert!(
        !cards.to_string().contains("cv.example"),
        "{status}: {cards}"
    );
    let (status, summary) = send(
        &state,
        &outsider,
        "POST",
        "/api/v2/threads:batchGet",
        Some(json!({"thread_ids": [first.thread_id, second.thread_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert_eq!(summary["threads"], json!([]));
    let query = title.replace(' ', "%20");
    let (status, candidates) = send(
        &state,
        &outsider,
        "GET",
        &format!("/api/v2/reading-lists/issue-candidates?q={query}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{candidates}");
    assert_eq!(candidates, json!([]));
}

/// The ambient cover pool shows the same mapping as the comic's card, so a
/// less trusted mapping with a lower id never supplies its art (#6521).
#[tokio::test]
async fn ambient_covers_show_the_elected_mapping() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = support::unique_suffix() % 1_000_000_000;
    let owner = reader(&state, "elect-ambient", &format!("Ambient Edition {suffix}")).await;

    let low_cover = "https://cv.example/ambient-low-id.jpg";
    let high_cover = "https://cv.example/ambient-high-id.jpg";
    let low = identity(&state, suffix * 10 + 3, low_cover).await;
    let high = identity(&state, suffix * 10 + 4, high_cover).await;
    confirm(&state, owner.issue_id, low, 0).await;
    confirm(&state, owner.issue_id, high, 0).await;
    let connection = state.pool.get().await.unwrap();
    connection
        .execute(
            "UPDATE issue_external_identity_mappings SET confidence = 0.95
             WHERE external_identity_id = $1",
            &[&high],
        )
        .await
        .unwrap();
    connection
        .execute(
            "UPDATE issues SET status = 'read' WHERE id = $1",
            &[&owner.issue_id],
        )
        .await
        .unwrap();
    drop(connection);

    let (status, pool) = send(&state, &owner, "GET", "/api/v2/ambientCovers", None).await;
    assert_eq!(status, StatusCode::OK, "{pool}");
    assert_eq!(pool["items"][0]["image_url"], high_cover, "{pool}");
    let (status, detail) = send(
        &state,
        &owner,
        "GET",
        &format!("/api/v2/issues/{}/comicvine", owner.issue_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["image_url"], high_cover);
}
