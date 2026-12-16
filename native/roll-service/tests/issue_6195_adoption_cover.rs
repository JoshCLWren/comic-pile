#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6195/#7110 regression: a CBL adoption returns its committed receipt
//! without any ComicVine cover work on the response path, and the existing
//! exact-issue metadata repair fills the canonical cover afterwards so the
//! Roll candidate and issue-card batch see it without anyone opening the
//! issue detail first.

use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
};
use bytes::Bytes;
use comicpile_roll_service::{
    config::Config,
    outbound::RecordingFakeOutbound,
    router,
    test_support::{self, TEST_JWT_SECRET},
    AppState,
};
use serde_json::{json, Value};
use std::sync::{atomic::AtomicUsize, Arc};
use tower::ServiceExt;

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);
/// Provider configuration is process-wide, so tests that set the key must not
/// run their provider section concurrently.
static PROVIDER_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";
const COVER: &str = "https://comicvine.gamespot.com/a/uploads/original/1/6195-cover.jpg";

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some(TEST_JWT_SECRET.into()),
        "RUST_ROLL_POOL_SIZE" => Some("2".into()),
        _ => None,
    })
    .unwrap();
    let state = Arc::new(test_support::test_app_state(config));
    let guard = test_support::reset_for_test(&state).await;
    let (token, csrf) = create_test_user(&state).await;
    seed_source(&state).await;
    (state, token, csrf, guard)
}

async fn create_test_user(state: &Arc<AppState>) -> (String, String) {
    let suffix = NEXT_CLIENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let username = format!("issue-6195-{suffix}");
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO users (username, created_at) VALUES ($1, NOW())",
        &[&username],
    )
    .await
    .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = jsonwebtoken::EncodingKey::from_secret(TEST_JWT_SECRET.as_bytes()).unwrap();
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": username, "jti": format!("jti-{suffix}"),
                "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap();
    (token, format!("csrf-{suffix}"))
}

async fn seed_source(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    let user_id: i32 = conn
        .query_one("SELECT id FROM users ORDER BY id DESC LIMIT 1", &[])
        .await
        .unwrap()
        .get(0);
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (6195, '{MIRROR_REPOSITORY}', 'rev-6195', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (6195, 6195, 'DC/Supreme/Supreme.cbl', 'Supreme 1992', 1, 'h-6195',
           'rev-6195', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (6195, 'comicvine', 'issue', '6195', '{{}}'::json, NOW(), NOW());
        INSERT INTO threads
          (id, user_id, title, issues_remaining, queue_position, status,
           total_issues, reading_progress, created_at)
        VALUES
          (6195, {user_id}, 'CBL: Supreme (1992)', 1, 1, 'active', 1, 'not_started', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (6195, 6195, '1', 'unread', NOW(), 0);
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json,
           created_at, updated_at)
        VALUES (6195, 6195, 'confirmed', 'cbl_adoption_commit', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (6195, 6195, 0, 'CBL: Supreme (1992)', '1', 1992, 1992, 6195, NULL, NOW());
        "#
    ))
    .await
    .unwrap();
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            // Exercise the fallback manual repair when background delivery is lost.
            .extension(comicpile_roll_service::auth::BackgroundTasks::new(drop))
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
}

#[tokio::test]
async fn exact_issue_retry_saves_cover_without_replacing_the_mapping() {
    // #6346: a confirmed exact mapping whose cover is absent must be
    // refreshable through the existing exact-issue retry path. The retry saves
    // the provider cover, keeps the same identity mapping, adds no series
    // mapping and makes one bounded provider request.
    let _provider_env = PROVIDER_ENV_LOCK.lock().await;
    let previous_key = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let (state, token, csrf, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let user_id: i32 = conn
        .query_one("SELECT id FROM users ORDER BY id DESC LIMIT 1", &[])
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status,
                              total_issues, reading_progress, created_at)
         VALUES (6196, $1, 'Retry Cover', 1, 1, 'active', 1, 'not_started', NOW())",
        &[&user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (6197, 6196, '1', 'unread', NOW(), 0)",
        &[],
    )
    .await
    .unwrap();
    // Confirmed exact identity without any stored artwork.
    conn.execute(
        "INSERT INTO external_identities
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES (6198, 'comicvine', 'issue', '6199', '{\"issue_number\":\"1\"}'::json, NOW(), NOW())",
        &[],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
           (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
         VALUES (6197, 6198, 'confirmed', 'user_series_confirmation', '{}'::json, NOW(), NOW())",
        &[],
    )
    .await
    .unwrap();
    // An existing series association: the retry must not create another one.
    conn.execute(
        "INSERT INTO external_identities
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES (6200, 'comicvine', 'series', '6195-series', '{\"name\":\"Supreme\"}'::json, NOW(), NOW())",
        &[],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO thread_external_series_mappings
           (thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
         VALUES (6196, 6200, 'confirmed', 'user_series_confirmation', 1.0, NOW(), NOW())",
        &[],
    )
    .await
    .unwrap();
    drop(conn);

    let fake = state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state installs the recording fake");
    fake.push_ok(
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(
            json!({
                "status_code": 1,
                "results": {
                    "id": 6199,
                    "name": "Retry Cover",
                    "issue_number": "1",
                    "cover_date": null,
                    "store_date": null,
                    "image": {"original_url": COVER},
                    "volume": {"id": 77, "name": "Supreme"},
                    "person_credits": [{"id": 1, "name": "Writer", "role": "writer"}],
                    "character_credits": [],
                    "team_credits": [],
                    "story_arc_credits": [],
                    "date_last_updated": null,
                    "site_detail_url": null,
                }
            })
            .to_string(),
        ),
    );

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/comicvine/issues/6197/metadata:refresh",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"], "complete", "{body}");
    assert_eq!(body["refreshed"], true, "{body}");

    let conn = state.pool.get().await.unwrap();
    let metadata_text: String = conn
        .query_one(
            "SELECT metadata_json::text FROM external_identities WHERE id = 6198",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let metadata: Value = serde_json::from_str(&metadata_text).unwrap();
    assert_eq!(metadata["primary_image"], json!(COVER), "{metadata}");
    let mappings: Vec<(i32, i32)> = conn
        .query(
            "SELECT issue_id, external_identity_id FROM issue_external_identity_mappings
             WHERE issue_id = 6197 AND status = 'confirmed'",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(mappings, vec![(6197, 6198)]);
    let series_mappings: i64 = conn
        .query_one(
            "SELECT count(*) FROM thread_external_series_mappings WHERE thread_id = 6196",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_mappings, 1);
    assert_eq!(fake.calls().len(), 1);

    match previous_key {
        Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
}

#[tokio::test]
async fn adoption_returns_without_cover_work_and_exact_issue_repair_fills_cover() {
    // #7110: the commit must return its receipt promptly with no provider
    // calls at all — queued provider work would have been consumed by the
    // old post-commit hydration. The cover arrives later through the
    // existing exact-issue repair, which writes the same canonical row.
    let _provider_env = PROVIDER_ENV_LOCK.lock().await;
    let previous_key = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let (state, token, csrf, _guard) = setup().await;

    let fake = state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state installs the recording fake");

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/6195/adoption-commits",
        json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "h-6195",
            "revision_sha": "rev-6195",
            "idempotency_key": "7110-6195-adoption"
        }),
    )
    .await;
    assert!(
        status == StatusCode::CREATED || status == StatusCode::OK,
        "{status} {body}"
    );
    assert!(
        body["created_positions"]
            .as_array()
            .is_some_and(|a| a.is_empty())
            || body["created_positions"] == json!([0]),
        "{body}"
    );
    assert_eq!(
        fake.calls().len(),
        0,
        "a committed adoption must not spend provider work on its response path"
    );

    // Membership is intact and the missing cover blocks nothing: the shared
    // identity metadata is still empty right after the prompt receipt.
    let conn = state.pool.get().await.unwrap();
    let metadata_text: String = conn
        .query_one(
            "SELECT metadata_json::text FROM external_identities
             WHERE provider='comicvine' AND entity_type='issue' AND external_id='6195'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let metadata: Value = serde_json::from_str(&metadata_text).unwrap();
    assert!(
        metadata.get("primary_image").is_none(),
        "no cover may be written by the commit itself: {metadata}"
    );
    drop(conn);

    // The existing exact-issue repair fills the canonical cover on demand.
    fake.push_ok(
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(
            json!({
                "status_code": 1,
                "results": {
                    "id": 6195,
                    "name": "Supreme",
                    "issue_number": "1",
                    "cover_date": null,
                    "store_date": null,
                    "image": {"original_url": COVER},
                    "volume": {"id": 77, "name": "Supreme"},
                    "person_credits": [{"id": 1, "name": "Writer", "role": "writer"}],
                    "character_credits": [],
                    "team_credits": [],
                    "story_arc_credits": [],
                    "date_last_updated": null,
                    "site_detail_url": null,
                }
            })
            .to_string(),
        ),
    );
    let (status, refresh) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/comicvine/issues/6195/metadata:refresh",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refresh}");
    assert_eq!(refresh["refreshed"], true, "{refresh}");
    assert_eq!(fake.calls().len(), 1);

    // The shared identity metadata now carries the cover for every surface.
    let conn = state.pool.get().await.unwrap();
    let metadata_text: String = conn
        .query_one(
            "SELECT metadata_json::text FROM external_identities
             WHERE provider='comicvine' AND entity_type='issue' AND external_id='6195'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let metadata: Value = serde_json::from_str(&metadata_text).unwrap();
    assert_eq!(metadata["primary_image"], json!(COVER), "{metadata}");

    // The bounded issue-card projection used by the die and CANDIDATES sees it
    // on the first read; no detail hydration or reload is involved.
    let issue_id: i32 = conn
        .query_one(
            "SELECT i.id FROM issues i
             JOIN issue_external_identity_mappings m ON m.issue_id=i.id
             JOIN external_identities e ON e.id=m.external_identity_id
             WHERE e.provider='comicvine' AND e.external_id='6195' LIMIT 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let (status, cards) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/issues/cards",
        json!({"issue_ids": [issue_id]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cards}");
    assert_eq!(
        cards["items"][0]["cover_image_url"],
        json!(COVER),
        "{cards}"
    );

    match previous_key {
        Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
}

#[path = "issue_6195_adoption_cover/confirmed.rs"]
mod confirmed;
