#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7110 regressions: a committed adoption returns its durable receipt
//! promptly (no ComicVine work on the response path), a failure before the
//! transaction commits leaves no partial adoption, and a retry with the same
//! frozen fingerprint replays the receipt idempotently.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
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
const SOURCE_ID: i32 = 711001;
const CONTENT_HASH: &str = "h-7110";
const REVISION_SHA: &str = "rev-7110";
const ENTRY_COUNT: i32 = 228;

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
    seed_large_source(&state).await;
    (state, token, csrf, guard)
}

async fn create_test_user(state: &Arc<AppState>) -> (String, String) {
    let suffix = NEXT_CLIENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let username = format!("issue-7110-{suffix}");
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

/// Seed the #5522 incident scale (228 entries) with numeric ComicVine IDs, so
/// the old post-commit hydration would have had real provider work to do.
async fn seed_large_source(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES ({SOURCE_ID}, '{MIRROR_REPOSITORY}-7110', '{REVISION_SHA}', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          ({SOURCE_ID}, {SOURCE_ID}, 'Marvel/Alpha Flight (1983)/Alpha Flight.cbl',
           'Alpha Flight (1983)', {ENTRY_COUNT}, '{CONTENT_HASH}',
           '{REVISION_SHA}', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT {SOURCE_ID} * 10 + g, 'comicvine', 'issue', format('71%s', g), '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, {last}) AS g;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        SELECT {SOURCE_ID} * 10 + g, {SOURCE_ID}, g, 'Alpha Flight', g::text, 1983, 1983,
               {SOURCE_ID} * 10 + g, NOW()
        FROM generate_series(0, {last}) AS g;
        "#,
        last = ENTRY_COUNT - 1,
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

async fn post_commit(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("POST")
            .uri(format!(
                "/api/v2/reading-lists/{SOURCE_ID}/adoption-commits"
            ))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

fn frozen_payload(entry_decisions: Value) -> Value {
    json!({
        "entry_decisions": entry_decisions,
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": CONTENT_HASH,
        "revision_sha": REVISION_SHA,
        "idempotency_key": "7110-large-replay"
    })
}

async fn adoption_counts(state: &Arc<AppState>) -> (i64, i64, i64, i64) {
    let conn = state.pool.get().await.unwrap();
    let lists: i64 = conn
        .query_one("SELECT count(*)::bigint FROM custom_cbl_lists", &[])
        .await
        .unwrap()
        .get(0);
    let entries: i64 = conn
        .query_one("SELECT count(*)::bigint FROM custom_cbl_entries", &[])
        .await
        .unwrap()
        .get(0);
    let links: i64 = conn
        .query_one("SELECT count(*)::bigint FROM custom_cbl_source_links", &[])
        .await
        .unwrap()
        .get(0);
    let receipts: i64 = conn
        .query_one("SELECT count(*)::bigint FROM cbl_adoption_receipts", &[])
        .await
        .unwrap()
        .get(0);
    (lists, entries, links, receipts)
}

#[tokio::test]
async fn large_adoption_skips_provider_work_and_replays_the_same_fingerprint() {
    let _provider_env = PROVIDER_ENV_LOCK.lock().await;
    let previous_key = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let (state, token, csrf, _guard) = setup().await;

    let fake = state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state installs the recording fake");
    // A provider that never answers: any cover work on the response path
    // would consume this hang and record a call. The commit must do neither.
    fake.push_hang();

    let payload = frozen_payload(json!({}));
    let (status, body) = post_commit(&state, &token, &csrf, payload.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert_eq!(
        body["created_positions"].as_array().map(Vec::len),
        Some(ENTRY_COUNT as usize),
        "every adopted entry commits atomically: {body}"
    );
    assert_eq!(
        fake.calls().len(),
        0,
        "the committed receipt must return without provider work (#7110)"
    );
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));

    // Response lost after commit: the frozen retry replays the durable
    // receipt byte-for-byte and writes nothing a second time.
    let (replay_status, replay_body) = post_commit(&state, &token, &csrf, payload).await;
    assert_eq!(
        replay_status,
        StatusCode::CREATED,
        "{replay_status} {replay_body}"
    );
    assert_eq!(replay_body, body, "receipt replay must be identical");
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));
    assert_eq!(fake.calls().len(), 0);

    // The same key with changed choices is a different fingerprint: it must
    // never silently replay or recommit over the committed membership.
    let first_entry_id = SOURCE_ID * 10;
    let (changed_status, changed_body) = post_commit(
        &state,
        &token,
        &csrf,
        frozen_payload(json!({ first_entry_id.to_string(): "exclude" })),
    )
    .await;
    assert_eq!(
        changed_status,
        StatusCode::CONFLICT,
        "{changed_status} {changed_body}"
    );
    assert_eq!(
        changed_body["detail"]["code"], "already_adopted",
        "{changed_body}"
    );
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));

    match previous_key {
        Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
}

#[tokio::test]
async fn failures_before_commit_leave_no_partial_adoption() {
    let (state, token, csrf, _guard) = setup().await;

    // Stale fingerprint: refused before any write.
    let mut stale = frozen_payload(json!({}));
    stale["content_hash"] = json!("stale-hash");
    let (status, body) = post_commit(&state, &token, &csrf, stale).await;
    assert_eq!(status, StatusCode::CONFLICT, "{status} {body}");
    assert_eq!(body["detail"]["code"], "stale_preview", "{body}");
    assert_eq!(adoption_counts(&state).await, (0, 0, 0, 0));

    // Database outage before commit: the handler answers the adoption 503
    // and cannot have written anything through the unreachable pool.
    let secret = TEST_JWT_SECRET;
    let outage = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => {
                Some("postgresql://127.0.0.1:1/unreachable?connect_timeout=1".into())
            }
            "RUST_ROLL_JWT_SECRET" => Some(secret.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("1000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()).unwrap();
    let outage_token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": "reader", "jti": "7110-outage", "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap();
    let (status, body) = send(
        &outage,
        Request::builder()
            .method("POST")
            .uri(format!(
                "/api/v2/reading-lists/{SOURCE_ID}/adoption-commits"
            ))
            .header(header::AUTHORIZATION, format!("Bearer {outage_token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-csrf-token", "csrf")
            .header(header::COOKIE, "csrf_token=csrf")
            .body(Body::from(frozen_payload(json!({})).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{status} {body}");
    assert_eq!(body["error"]["code"], "database_unavailable", "{body}");
    assert_eq!(adoption_counts(&state).await, (0, 0, 0, 0));

    // The same frozen payload then commits exactly once against the real
    // database — the earlier failures left nothing partial to duplicate.
    let (status, body) = post_commit(&state, &token, &csrf, frozen_payload(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));
}

/// #7110: a lost response recovered after the shared source advances must
/// still return the committed list. The durable receipt is checked before
/// the stale-fingerprint refusal, so the exact frozen replay navigates to
/// the one canonical list; a fresh payload against the advanced source is
/// still refused as stale and writes nothing.
#[tokio::test]
async fn frozen_replay_after_source_advances_returns_the_committed_receipt() {
    let (state, token, csrf, _guard) = setup().await;
    let payload = frozen_payload(json!({}));
    let (status, body) = post_commit(&state, &token, &csrf, payload.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));

    // The catalog syncs a new revision after the commit but before the
    // reader's frozen retry arrives.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE cbl_source_lists SET content_hash = 'h-7110-2', revision_sha = 'rev-7110-2' WHERE id = $1",
        &[&SOURCE_ID],
    )
    .await
    .unwrap();
    drop(conn);

    // The exact frozen replay returns the identical receipt — never a
    // false stale preview over a save that already committed.
    let (replay_status, replay_body) = post_commit(&state, &token, &csrf, payload).await;
    assert_eq!(
        replay_status,
        StatusCode::CREATED,
        "{replay_status} {replay_body}"
    );
    assert_eq!(replay_body, body, "receipt replay must be identical");
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));

    // A different payload against the advanced source is not a replay: the
    // stale-fingerprint refusal still applies and writes nothing.
    let mut fresh = frozen_payload(json!({}));
    fresh["content_hash"] = json!(CONTENT_HASH);
    fresh["revision_sha"] = json!(REVISION_SHA);
    fresh["idempotency_key"] = json!("7110-fresh-after-advance");
    let (stale_status, stale_body) = post_commit(&state, &token, &csrf, fresh).await;
    assert_eq!(
        stale_status,
        StatusCode::CONFLICT,
        "{stale_status} {stale_body}"
    );
    assert_eq!(
        stale_body["detail"]["code"], "stale_preview",
        "{stale_body}"
    );
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));
}

/// #7110: a lost response recovered after the shared source is deactivated
/// must still return the committed list. The durable receipt is checked
/// before the active-source refusal, so the exact frozen replay navigates to
/// the one canonical list; a fresh payload is still refused and writes
/// nothing.
#[tokio::test]
async fn frozen_replay_after_source_deactivates_returns_the_committed_receipt() {
    let (state, token, csrf, _guard) = setup().await;
    let payload = frozen_payload(json!({}));
    let (status, body) = post_commit(&state, &token, &csrf, payload.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));

    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE cbl_source_lists SET active = FALSE WHERE id = $1",
        &[&SOURCE_ID],
    )
    .await
    .unwrap();
    drop(conn);

    let (replay_status, replay_body) = post_commit(&state, &token, &csrf, payload).await;
    assert_eq!(
        replay_status,
        StatusCode::CREATED,
        "{replay_status} {replay_body}"
    );
    assert_eq!(replay_body, body, "receipt replay must be identical");
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));

    // A matching payload from another reader must not reveal this receipt.
    let (other_token, other_csrf) = create_test_user(&state).await;
    let (other_status, other_body) =
        post_commit(&state, &other_token, &other_csrf, frozen_payload(json!({}))).await;
    assert_eq!(
        other_status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{other_body}"
    );
    assert_eq!(other_body["detail"]["code"], "adoption_error");
    assert!(other_body.get("custom_cbl_list_id").is_none());

    let mut fresh = frozen_payload(json!({}));
    fresh["idempotency_key"] = json!("7110-fresh-after-deactivate");
    let (refused_status, refused_body) = post_commit(&state, &token, &csrf, fresh).await;
    assert_eq!(
        refused_status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{refused_status} {refused_body}"
    );
    assert_eq!(
        refused_body["detail"]["message"], "CBL source list is not active",
        "{refused_body}"
    );
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));
}

/// #7110 sibling-writer race: two concurrent commits carrying the same
/// frozen request (the automatic ambiguous replay racing a manual
/// "Retry original save") must converge on one list, one link and one
/// receipt. The per-reader queue lock plus the reader-row lock serialize
/// the writers, so the loser replays the winner's durable receipt.
#[tokio::test]
async fn concurrent_frozen_commits_converge_on_one_receipt() {
    let (state, token, csrf, _guard) = setup().await;
    let payload = frozen_payload(json!({}));

    let (first, second) = tokio::join!(
        post_commit(&state, &token, &csrf, payload.clone()),
        post_commit(&state, &token, &csrf, payload),
    );
    assert_eq!(first.0, StatusCode::CREATED, "{} {}", first.0, first.1);
    assert_eq!(second.0, StatusCode::CREATED, "{} {}", second.0, second.1);
    assert_eq!(
        first.1, second.1,
        "both writers must observe the one committed receipt"
    );
    assert_eq!(adoption_counts(&state).await, (1, 228, 1, 1));
}
