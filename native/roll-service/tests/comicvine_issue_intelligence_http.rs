#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for the owner-scoped
//! `GET /api/v2/issues/{issue_id}/comicvine` read.
//!
//! The canonical publisher must come from the thread's confirmed series only
//! when that series is the exact issue's provider volume. A corrected issue
//! from another run keeps its own series identity, and an issue-only mapping
//! still resolves the publisher stored on the issue metadata.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database) and
//! hard-fails without it. Request and row-seeding helpers live in
//! [`comicvine_v2_support`].

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use comicpile_roll_service::{config::Config, test_support, AppState};
use comicvine_v2_support::{call, issue, register_user, send, thread, unique_suffix, Conn};
use serde_json::{json, Value};
use std::sync::Arc;

/// `(state, bearer token, csrf token, user id)`.
struct Session {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
}

async fn setup(prefix: &str) -> (Session, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let app = test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    );
    let state = Arc::new(app);
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (
        Session {
            state,
            token,
            csrf,
            user_id,
        },
        guard,
    )
}

async fn connection(session: &Session) -> Conn {
    session.state.pool.get().await.unwrap()
}

/// A ComicVine series identity carrying a provider publisher.
async fn series_identity(conn: &Conn, volume_id: i32, publisher: &str) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities \
         (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'series', $1, $2, NOW(), NOW()) RETURNING id",
        &[
            &volume_id.to_string(),
            &json!({"name": format!("Series {volume_id}"), "publisher": publisher}),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

/// A ComicVine issue identity carrying its own provider volume and publisher.
async fn issue_identity(conn: &Conn, external_id: &str, volume_id: i32, publisher: &str) -> i32 {
    conn.query_one(
        "INSERT INTO external_identities \
         (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
        &[
            &external_id,
            &json!({
                "name": format!("Issue {external_id}"),
                "issue_number": "3",
                "volume": {"id": volume_id, "name": format!("Volume {volume_id}")},
                "publisher": publisher,
            }),
        ],
    )
    .await
    .unwrap()
    .get(0)
}

async fn map_thread_series(conn: &Conn, thread_id: i32, identity_id: i32) {
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
         (thread_id, external_identity_id, status, confidence, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 0.9, NOW(), NOW())",
        &[&thread_id, &identity_id],
    )
    .await
    .unwrap();
}

async fn map_issue(conn: &Conn, issue_id: i32, identity_id: i32) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, confidence, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 0.9, NOW(), NOW())",
        &[&issue_id, &identity_id],
    )
    .await
    .unwrap();
}

async fn publisher_for(session: &Session, issue_id: i32) -> Value {
    let (status, body) = send(
        &session.state,
        call(
            "GET",
            &format!("/api/v2/issues/{issue_id}/comicvine"),
            &session.token,
            &session.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    body["publisher"].clone()
}

#[tokio::test]
async fn thread_series_for_another_volume_does_not_supply_publisher() {
    let (session, _guard) = setup("cvi-conflict").await;
    let conn = connection(&session).await;
    let thread_id = thread(&conn, session.user_id, "Corrected Run").await;
    let issue_id = issue(&conn, thread_id, "3", 1).await;
    // The thread is confirmed to volume 100, but this exact issue was later
    // corrected to volume 200 and carries its own publisher.
    let thread_series = series_identity(&conn, 100, "Thread Publisher").await;
    map_thread_series(&conn, thread_id, thread_series).await;
    let exact = issue_identity(&conn, "9001", 200, "Issue Publisher").await;
    map_issue(&conn, issue_id, exact).await;

    assert_eq!(
        publisher_for(&session, issue_id).await,
        json!("Issue Publisher"),
        "an unrelated thread series must not override the exact issue's publisher"
    );
}

#[tokio::test]
async fn issue_only_mapping_still_resolves_publisher_from_issue_metadata() {
    let (session, _guard) = setup("cvi-issue-only").await;
    let conn = connection(&session).await;
    let thread_id = thread(&conn, session.user_id, "Unmapped Series").await;
    let issue_id = issue(&conn, thread_id, "3", 1).await;
    let exact = issue_identity(&conn, "9002", 200, "Issue Only Publisher").await;
    map_issue(&conn, issue_id, exact).await;

    assert_eq!(
        publisher_for(&session, issue_id).await,
        json!("Issue Only Publisher"),
        "the issue fallback must resolve without a thread series mapping"
    );
}

#[tokio::test]
async fn thread_series_matching_the_issue_volume_supplies_publisher() {
    let (session, _guard) = setup("cvi-match").await;
    let conn = connection(&session).await;
    let thread_id = thread(&conn, session.user_id, "Matched Run").await;
    let issue_id = issue(&conn, thread_id, "3", 1).await;
    let thread_series = series_identity(&conn, 200, "Canonical Series Publisher").await;
    map_thread_series(&conn, thread_id, thread_series).await;
    let exact = issue_identity(&conn, "9003", 200, "Issue Publisher").await;
    map_issue(&conn, issue_id, exact).await;

    assert_eq!(
        publisher_for(&session, issue_id).await,
        json!("Canonical Series Publisher"),
        "the matching confirmed series publisher stays canonical"
    );
}

#[tokio::test]
async fn typed_read_parity_for_key_variant_fixture() {
    let (session, _guard) = setup("cvi-parity").await;
    let conn = connection(&session).await;
    let thread_id = thread(&conn, session.user_id, "Parity Run").await;
    let issue_id = issue(&conn, thread_id, "6", 1).await;

    // Seed a confirmed series (publisher comes from typed series when volume matches).
    let series = series_identity(&conn, 4050, "DC Comics").await;
    map_thread_series(&conn, thread_id, series).await;

    // Fixture with key variants: volume object, publisher object, person_credits merge,
    // story_arc_credits/character_credits/team_credits, and rich metadata fields.
    let metadata = json!({
        "name": "Going For It",
        "issue_number": "6",
        "cover_date": "1988-03-01",
        "store_date": "1988-03-24",
        "description": "<p>John faces <b>danger</b>.</p>",
        "image_url": "https://img.example/cover.jpg",
        "site_detail_url": "https://comicvine.example/issue/29319/",
        "volume": {"id": 4050, "name": "Hellblazer"},
        "publisher": {"id": 10, "name": "Issue Publisher"},
        "person_credits": [
            {"id": 1, "name": "Jamie Delano", "role": "writer"},
            {"id": 2, "name": "John Ridgway", "role": "artist, cover"},
            {"id": 1, "name": "Jamie Delano", "role": "plotter"}
        ],
        "story_arc_credits": [{"id": 77, "name": "Arc One", "site_detail_url": "https://comicvine.example/arc/77/"}],
        "character_credits": [{"id": 88, "name": "John Constantine", "site_detail_url": "https://comicvine.example/char/88/"}],
        "team_credits": [{"id": 99, "name": "Team X", "site_detail_url": "https://comicvine.example/team/99/"}],
        "raw_provider_payload": {
            "id": 29319,
            "name": "Going For It",
            "issue_number": "6",
            "cover_date": "1988-03-01",
            "store_date": "1988-03-24",
            "image": {"original_url": "https://img.example/cover.jpg"},
            "volume": {"id": 4050, "name": "Hellblazer"},
            "person_credits": [
                {"id": 1, "name": "Jamie Delano", "role": "writer"},
                {"id": 2, "name": "John Ridgway", "role": "artist, cover"},
                {"id": 1, "name": "Jamie Delano", "role": "plotter"}
            ],
            "character_credits": [{"id": 88, "name": "John Constantine", "site_detail_url": "https://comicvine.example/char/88/"}],
            "team_credits": [{"id": 99, "name": "Team X", "site_detail_url": "https://comicvine.example/team/99/"}],
            "story_arc_credits": [{"id": 77, "name": "Arc One", "site_detail_url": "https://comicvine.example/arc/77/"}],
            "date_last_updated": "2026-01-01 00:00:00"
        },
        "deep_metadata_refreshed_at": chrono::Utc::now().to_rfc3339()
    });

    let identity_id: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at, provider_updated_at) \
             VALUES ('comicvine', 'issue', '29319', 'https://comicvine.example/issue/29319/', $1, NOW(), NOW(), '2026-01-01 00:00:00+00'::timestamptz) RETURNING id",
            &[&metadata],
        )
        .await
        .unwrap()
        .get(0);
    // Normalize into typed tables (the source of truth for the new read path).
    conn.execute(
        "SELECT public.comicvine_normalize($1)",
        &[&i64::from(identity_id)],
    )
    .await
    .unwrap();
    map_issue(&conn, issue_id, identity_id).await;

    let (status, body) = send(
        &session.state,
        call(
            "GET",
            &format!("/api/v2/issues/{issue_id}/comicvine?include_related=true"),
            &session.token,
            &session.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // Parity: same output shape/values the JSON-backed reader produced.
    assert_eq!(body["comicvine_issue_id"], "29319");
    assert_eq!(
        body["comicvine_url"],
        "https://comicvine.example/issue/29319/"
    );
    assert_eq!(body["series_name"], "Hellblazer");
    assert_eq!(body["series_id"], 4050);
    assert_eq!(body["publisher"], "DC Comics"); // confirmed series wins (volume matches)
    assert_eq!(body["issue_number"], "6");
    assert_eq!(body["name"], "Going For It");
    assert_eq!(body["description"], "John faces danger.");
    assert_eq!(body["image_url"], "https://img.example/cover.jpg");
    assert_eq!(body["cover_date"], "1988-03-01");
    assert_eq!(body["store_date"], "1988-03-24");
    // Creator merge + roles preserved.
    let creators = body["creators"].as_array().unwrap();
    assert_eq!(creators.len(), 2);
    assert_eq!(creators[0]["name"], "Jamie Delano");
    assert_eq!(creators[0]["creator_id"], 1);
    assert!(creators[0]["roles"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r == "writer"));
    assert!(creators[0]["roles"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r == "plotter"));
    assert_eq!(creators[1]["name"], "John Ridgway");
    // Related discovery groups from typed tables.
    assert_eq!(body["story_arcs"][0]["name"], "Arc One");
    assert_eq!(body["related_characters"][0]["name"], "John Constantine");
    assert_eq!(body["related_teams"][0]["name"], "Team X");
    assert_eq!(body["related_creators"][0]["name"], "Jamie Delano");
    assert_eq!(body["metadata_status"], "complete");
}
