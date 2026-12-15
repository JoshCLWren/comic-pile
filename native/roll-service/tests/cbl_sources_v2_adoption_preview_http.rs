#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for the read-only adoption preview singleton on
//! the canonical `cblSources` collection (#6503, parent #5714).
//!
//! These exercise the mounted router against the disposable PostgreSQL schema
//! and pin what #6503 requires of the new surface: unauthenticated requests
//! are 401; another reader's private list id and any missing/inactive source
//! are 404 (never 403 or a foreign row); shared previews stay owner-scoped;
//! two identical previews return byte-identical bodies while leaving lists,
//! history, graph and exclusions untouched; and the preview carries the source
//! `content_hash`/`revision_sha` fingerprint that the v2 Reading List
//! adoption-commit resource rejects with 409 once the source revision moves.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);

const MIRROR_REPOSITORY: &str = "/mnt/bigdata/CBL-ReadingLists";
const MIRROR_SOURCE_PATH: &str =
    "/mnt/bigdata/CBL-ReadingLists/DC/Mister Miracle (1989)/Mister Miracle.cbl";

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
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
    let (token, csrf) = register(&state, "cbl-adoption-preview").await;
    seed_catalog(&state).await;
    (state, token, csrf, guard)
}

/// Register a reader over HTTP and mint an arbitrary CSRF pair; the double-
/// submit middleware only requires the cookie and header to be equal.
async fn register(state: &Arc<AppState>, label: &str) -> (String, String) {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let (status, body) = send(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(
                "x-forwarded-for",
                format!(
                    "2001:db8::{:x}",
                    NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)
                ),
            )
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "username": username,
                    "email": format!("{username}@example.com"),
                    "password": "correct-horse-battery",
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    (token, format!("csrf-{suffix}"))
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

async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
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

async fn me_id(state: &Arc<AppState>, token: &str) -> i32 {
    let (status, me) = get(state, token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    me["id"].as_i64().unwrap() as i32
}

/// Row counts over every state class #6503 says a preview must not touch:
/// lists, entries, reading history, graph, plans, adoption receipts and
/// exclusions.
async fn row_counts(state: &Arc<AppState>) -> Value {
    let conn = state.pool.get().await.unwrap();
    let row = conn
        .query_one(
            "SELECT (SELECT count(*) FROM custom_cbl_lists),
                    (SELECT count(*) FROM custom_cbl_entries),
                    (SELECT count(*) FROM reading_orders),
                    (SELECT count(*) FROM continuity_plans),
                    (SELECT count(*) FROM reading_plan_sources),
                    (SELECT count(*) FROM cbl_adoption_receipts),
                    (SELECT count(*) FROM threads),
                    (SELECT count(*) FROM issues),
                    (SELECT count(*) FROM sessions),
                    (SELECT count(*) FROM snapshots),
                    (SELECT count(*) FROM collection_exclusions)",
            &[],
        )
        .await
        .unwrap();
    json!({
        "custom_cbl_lists": row.get::<_, i64>(0),
        "custom_cbl_entries": row.get::<_, i64>(1),
        "reading_orders": row.get::<_, i64>(2),
        "continuity_plans": row.get::<_, i64>(3),
        "reading_plan_sources": row.get::<_, i64>(4),
        "cbl_adoption_receipts": row.get::<_, i64>(5),
        "threads": row.get::<_, i64>(6),
        "issues": row.get::<_, i64>(7),
        "sessions": row.get::<_, i64>(8),
        "snapshots": row.get::<_, i64>(9),
        "collection_exclusions": row.get::<_, i64>(10),
    })
}

async fn seed_catalog(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (1, '{MIRROR_REPOSITORY}', 'rev-1', NOW(), NOW(), NOW());

        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES
          (1, 1, '{MIRROR_SOURCE_PATH}', 'Mister Miracle 1989', 5, 'h-mm', 'rev-1', TRUE, NOW(), NOW()),
          (2, 1, 'DC/JLI/JLI.cbl', 'JLI', 10, 'h-jli', 'rev-1', TRUE, NOW(), NOW()),
          (3, 1, 'Special/Percent%List.cbl', 'Percent%List', 1, 'h-pct', 'rev-1', TRUE, NOW(), NOW()),
          (4, 1, 'DC/Archived/Dead.cbl', 'Archived', 1, 'h-dead', 'rev-1', FALSE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (1, 'comicvine', 'issue', '4000-123', '{{}}'::json, NOW(), NOW()),
          (2, 'comicvine', 'series', '4050-9', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (1, 1, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (2, 1, 1, 'Mister Miracle', '2', 1989, 1989, 1, 2, NOW());

        -- A reader-owned list must never surface through the shared catalog route.
        INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
        VALUES (101, (SELECT id FROM users ORDER BY id DESC LIMIT 1),
                'PRIVATE READER LIST SHOULD NOT LEAK', 'loose', NOW(), NOW());
        "#
    ))
    .await
    .unwrap();
}

/// Two series with one owned unread issue each, so the shared list resolves
/// for its owner and stays unresolved for every other reader.
async fn seed_overlap_scenario(state: &Arc<AppState>, user_id: i32) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (40, '{MIRROR_REPOSITORY}-ov', 'rev-40', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (40, 40, 'DC/Overlap/Overlap.cbl', 'Overlap Event', 3, 'h-ov', 'rev-40', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (40, 'comicvine', 'issue', '4000-beta1', '{{}}'::json, NOW(), NOW()),
          (41, 'comicvine', 'issue', '4000-alpha1', '{{}}'::json, NOW(), NOW()),
          (42, 'comicvine', 'series', '4050-1000', '{{"start_year": 1999}}'::json, NOW(), NOW()),
          (43, 'comicvine', 'series', '4050-2000', '{{}}'::json, NOW(), NOW()),
          (44, 'comicvine', 'issue', '4000-ghost', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (40, 40, 1, 'Beta', '1', 2001, 2001, 40, 43, NOW()),
          (41, 40, 2, 'Alpha', '1', NULL, 1999, 41, 42, NOW()),
          (42, 40, 3, 'Ghost', '1', 2010, 2010, 44, NULL, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES
          (940, {user_id}, 'Alpha', 1, 90, 'active', 1, 'in_progress', NOW()),
          (941, {user_id}, 'Beta', 1, 91, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9401, 940, '1', 1, 'unread', NOW()), (9411, 941, '1', 1, 'unread', NOW());
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (940, 42, 'confirmed', 'test', NOW(), NOW()), (941, 43, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES (9401, 41, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()),
               (9411, 40, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        "#
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn adoption_preview_v2_is_repeatable_read_only_and_carries_the_fingerprint() {
    let (state, token, _csrf, _guard) = setup().await;
    let before = row_counts(&state).await;

    let (status, first) = get(&state, &token, "/api/v2/cblSources/1/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["source"]["source_list_id"], 1, "{first}");
    assert_eq!(
        first["source"]["source_path"], MIRROR_SOURCE_PATH,
        "the raw stored source_path is part of the fingerprint contract"
    );
    assert_eq!(first["source"]["content_hash"], "h-mm", "{first}");
    assert_eq!(first["source"]["revision_sha"], "rev-1", "{first}");
    assert!(first["total_positions"].as_i64().unwrap() >= 1, "{first}");
    assert!(first["entries"].is_array(), "{first}");
    assert!(
        first["summary"]["final_adopted_count"].is_number(),
        "{first}"
    );

    let (status, second) = get(&state, &token, "/api/v2/cblSources/1/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(first, second, "preview must be repeatable");

    let after = row_counts(&state).await;
    assert_eq!(
        before, after,
        "preview must mutate no lists, history, graph or exclusions"
    );
}

#[tokio::test]
async fn adoption_preview_v2_requires_authentication() {
    let (state, _token, _csrf, _guard) = setup().await;
    let (status, body) = send(
        &state,
        Request::builder()
            .method("GET")
            .uri("/api/v2/cblSources/1/adoptionPreview")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
}

#[tokio::test]
async fn adoption_preview_v2_cross_user_probes_are_404_and_stay_owner_scoped() {
    let (state, token, _csrf, _guard) = setup().await;
    let owner_id = me_id(&state, &token).await;
    seed_overlap_scenario(&state, owner_id).await;
    let (other, _other_csrf) = register(&state, "cbl-adoption-other").await;

    // Missing, inactive and reader-private list ids are the same 404: the
    // shared catalog route never reveals a custom_cbl_lists row, not even to
    // the reader who owns it (id 101 was seeded for the first registered user).
    for id in ["999999", "4", "101"] {
        let (status, body) = get(
            &state,
            &other,
            &format!("/api/v2/cblSources/{id}/adoptionPreview"),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{id}: {body}");
    }

    // The owner's own private list is equally absent from the shared catalog
    // collection: this route serves cbl_source_lists only.
    let (status, body) = get(&state, &token, "/api/v2/cblSources/101/adoptionPreview").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "owner private list: {body}");

    // The shared catalog is visible to the other reader, but their preview
    // never resolves the owner's issues.
    let before = row_counts(&state).await;
    let (status, mine) = get(&state, &token, "/api/v2/cblSources/40/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{mine}");
    let mine_resolved: Vec<_> = mine["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["resolved_issue_id"].is_number())
        .collect();
    assert!(
        !mine_resolved.is_empty(),
        "owner's preview must resolve: {mine}"
    );

    let (status, theirs) = get(&state, &other, "/api/v2/cblSources/40/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{theirs}");
    for entry in theirs["entries"].as_array().unwrap() {
        assert!(
            entry["resolved_issue_id"].is_null(),
            "another reader's issues must never resolve: {theirs}"
        );
    }
    let after = row_counts(&state).await;
    assert_eq!(before, after, "a foreign preview must mutate nothing");
}

#[tokio::test]
async fn adoption_preview_v2_fingerprint_conflicts_with_a_stale_source_revision() {
    let (state, token, csrf, _guard) = setup().await;
    let (status, preview) = get(&state, &token, "/api/v2/cblSources/1/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let stale_hash = preview["source"]["content_hash"]
        .as_str()
        .unwrap()
        .to_owned();
    let stale_rev = preview["source"]["revision_sha"]
        .as_str()
        .unwrap()
        .to_owned();

    // The shared source advances after the preview was taken.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE cbl_source_lists SET content_hash = 'h-mm-2', revision_sha = 'rev-2' WHERE id = 1",
        &[],
    )
    .await
    .unwrap();
    drop(conn);

    // The durable adoption-commit write rejects the stale fingerprint: 409.
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/1/adoption-commits",
        json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": stale_hash,
            "revision_sha": stale_rev,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["detail"]["code"], "stale_preview", "{body}");

    // The read-only preview surfaces the advanced revision immediately.
    let (status, refreshed) = get(&state, &token, "/api/v2/cblSources/1/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_eq!(refreshed["source"]["content_hash"], "h-mm-2", "{refreshed}");
    assert_eq!(refreshed["source"]["revision_sha"], "rev-2", "{refreshed}");
}
