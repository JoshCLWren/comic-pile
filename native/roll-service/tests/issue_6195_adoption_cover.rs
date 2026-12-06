#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6195 regression: a CBL adoption must hydrate the canonical cover so the
//! Roll candidate and issue-card batch see it on first paint, without anyone
//! opening the issue detail first.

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
async fn adoption_hydrates_cover_for_cards_without_detail_visit() {
    let previous_key = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let (state, token, csrf, _guard) = setup().await;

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
                "results": [{"id": 6195, "image": {"original_url": COVER}}]
            })
            .to_string(),
        ),
    );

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
            "revision_sha": "rev-6195"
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

    // #6126: a successful adoption updates the compatibility Plan snapshot,
    // so the normalized membership that plan detail, tags and rule compilation
    // read must be rebuilt in the same commit.
    let plan_id = body["id"].as_i64().expect("adopted plan id") as i32;
    let conn = state.pool.get().await.unwrap();
    let membership: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM reading_plan_issues WHERE plan_id = $1",
            &[&plan_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        membership, 1,
        "adoption must keep normalized Plan membership in sync with its nodes"
    );
    drop(conn);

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
