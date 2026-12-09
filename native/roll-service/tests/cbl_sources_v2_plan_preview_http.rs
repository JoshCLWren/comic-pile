#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for the AIP-136 custom methods on the canonical
//! `cblSources` collection (#6504, parent #5714).
//!
//! These exercise the mounted router against the disposable PostgreSQL schema
//! and pin what #5714 requires of `POST ...:planAdoption` and
//! `POST ...:previewReadingGraph`: both are read-only calculations that repeat
//! byte-identically and mutate no list, decision, history or graph row; the
//! plan equals the GET adoption preview with empty decisions; invalid ids,
//! malformed JSON and unknown actions keep the production 422/404 envelopes;
//! and a Reading List owned by another reader is 404, never a foreign row.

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
const ISSUE_ID: &str = "4000-123";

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
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let (token, csrf) = register(&state, "cbl-sources-v2-plan").await;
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

async fn post_raw(
    state: &Arc<AppState>,
    token: Option<&str>,
    csrf: &str,
    uri: &str,
    body: &str,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method("POST").uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    send(
        state,
        builder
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

/// Row counts over every state class #5714 says these previews must not touch:
/// lists, entries, overlap decisions, plans, adoption history, graph,
/// reading history and exclusions.
async fn row_counts(state: &Arc<AppState>) -> Value {
    let conn = state.pool.get().await.unwrap();
    let row = conn
        .query_one(
            "SELECT (SELECT count(*) FROM custom_cbl_lists),
                    (SELECT count(*) FROM custom_cbl_entries),
                    (SELECT count(*) FROM custom_cbl_overlap_decisions),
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
        "custom_cbl_overlap_decisions": row.get::<_, i64>(2),
        "reading_orders": row.get::<_, i64>(3),
        "continuity_plans": row.get::<_, i64>(4),
        "reading_plan_sources": row.get::<_, i64>(5),
        "cbl_adoption_receipts": row.get::<_, i64>(6),
        "threads": row.get::<_, i64>(7),
        "issues": row.get::<_, i64>(8),
        "sessions": row.get::<_, i64>(9),
        "snapshots": row.get::<_, i64>(10),
        "collection_exclusions": row.get::<_, i64>(11),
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
          (4, 1, 'DC/Archived/Dead.cbl', 'Archived', 1, 'h-dead', 'rev-1', FALSE, NOW(), NOW());

        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (1, 'comicvine', 'issue', '{ISSUE_ID}', '{{}}'::json, NOW(), NOW()),
          (2, 'comicvine', 'series', '4050-9', '{{}}'::json, NOW(), NOW());

        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (1, 1, 0, 'Mister Miracle', '1', 1989, 1989, 1, 2, NOW()),
          (2, 1, 1, 'Mister Miracle', '2', 1989, 1989, 1, 2, NOW());
        "#
    ))
    .await
    .unwrap();
}

/// Two series with one owned unread issue each, so the shared list 40 has a
/// resolvable selection for its owner and stays unresolved for every other
/// reader.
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
async fn plan_adoption_v2_equals_the_get_preview_and_is_read_only() {
    let (state, token, csrf, _guard) = setup().await;
    let user_id = me_id(&state, &token).await;
    seed_overlap_scenario(&state, user_id).await;
    let before = row_counts(&state).await;

    let (status, preview) = get(&state, &token, "/api/v2/cblSources/40/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{preview}");

    let plan = json!({"series_decisions": {}, "entry_decisions": {}});
    let (status, first) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        plan.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(
        first, preview,
        "the AIP-136 plan is the GET adoption preview with empty decisions"
    );

    let (status, second) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        plan,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(first, second, "planAdoption must be repeatable");

    let after = row_counts(&state).await;
    assert_eq!(
        before, after,
        "planAdoption must mutate no list, decision, history or graph row"
    );
}

#[tokio::test]
async fn plan_adoption_v2_keeps_the_production_validation_envelopes() {
    let (state, token, csrf, _guard) = setup().await;
    let validation_failed = json!({"detail": "Validation failed"});

    // Unauthenticated callers never reach the calculation.
    let (status, body) = post_raw(
        &state,
        None,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        "{}",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");

    // A non-integer source id and malformed JSON are the production 422.
    for (uri, raw) in [
        ("/api/v2/cblSources/abc:planAdoption", "{}"),
        ("/api/v2/cblSources/40:planAdoption", "{not json"),
    ] {
        let (status, body) = post_raw(&state, Some(&token), &csrf, uri, raw).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {body}");
        assert_eq!(body, validation_failed, "{uri}");
    }

    // Missing and inactive shared lists are one 404.
    for id in ["999999", "4"] {
        let uri = format!("/api/v2/cblSources/{id}:planAdoption");
        let (status, body) = post_json(
            &state,
            &token,
            &csrf,
            &uri,
            json!({"series_decisions": {}, "entry_decisions": {}}),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{id}: {body}");
    }
}

#[tokio::test]
async fn reading_graph_preview_v2_is_repeatable_read_only_and_owner_scoped() {
    let (state, token, csrf, _guard) = setup().await;
    let owner_id = me_id(&state, &token).await;
    seed_overlap_scenario(&state, owner_id).await;
    let (other, _other_csrf) = register(&state, "cbl-graph-other").await;
    let other_id = me_id(&state, &other).await;

    // One Reading List per reader: the owner's target resolves, the other
    // reader's identical id never does.
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
        VALUES (500, {other_id}, 'Other reader list', 'strict', NOW(), NOW()),
               (501, {owner_id}, 'Owner list', 'strict', NOW(), NOW());
        "#
    ))
    .await
    .unwrap();
    drop(conn);

    let before = row_counts(&state).await;
    let body = json!({"included_positions": [1, 2]});
    let (status, first) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["source_list_id"], 40, "{first}");
    assert_eq!(first["content_hash"], "h-ov", "{first}");
    assert_eq!(first["revision_sha"], "rev-40", "{first}");
    assert!(first["issues"].is_array(), "{first}");

    let (status, second) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(first, second, "previewReadingGraph must be repeatable");

    // The owner targeting their own Reading List gets the projected graph.
    let (status, owned) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        json!({"included_positions": [1, 2], "target_list_id": 501}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{owned}");

    // The same target owned by another reader is 404, not a foreign row.
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        json!({"included_positions": [1, 2], "target_list_id": 500}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["detail"]["code"], "reading_list_not_found", "{body}");

    // Another reader's snapshot never resolves the owner's issues either.
    let (status, body) = post_json(
        &state,
        &other,
        &_other_csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        json!({"included_positions": [1, 2]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        body["detail"]["code"], "unresolved_source_position",
        "{body}"
    );

    let after = row_counts(&state).await;
    assert_eq!(
        before, after,
        "previewReadingGraph must mutate no list, decision, history or graph row"
    );
}

#[tokio::test]
async fn cbl_source_v2_action_dispatch_rejects_unknown_shapes() {
    let (state, token, csrf, _guard) = setup().await;

    // An unknown colon action and a colon-less POST are the same 404.
    for uri in ["/api/v2/cblSources/1:nope", "/api/v2/cblSources/1"] {
        let (status, body) = post_json(&state, &token, &csrf, uri, json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {body}");
    }

    // Malformed source ids keep the production 422 on both custom methods.
    for uri in [
        "/api/v2/cblSources/abc:previewReadingGraph",
        "/api/v2/cblSources/1.5:planAdoption",
    ] {
        let (status, body) = post_json(&state, &token, &csrf, uri, json!({})).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {body}");
        assert_eq!(body, json!({"detail": "Validation failed"}), "{uri}");
    }
}
