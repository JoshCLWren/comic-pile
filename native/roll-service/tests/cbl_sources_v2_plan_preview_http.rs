#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP parity and non-mutation tests for the two read-only AIP-136
//! calculations on the canonical `cblSources` collection (#6504).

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

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    i32,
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
    let (token, csrf) = register(&state, "cbl-plan-preview").await;
    let owner_id = me_id(&state, &token).await;
    seed_scenario(&state, owner_id).await;
    (state, token, csrf, owner_id, guard)
}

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
                json!({"username": username, "email": format!("{username}@example.com"),
                       "password": "correct-horse-battery"})
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["access_token"].as_str().unwrap().to_owned(),
        format!("csrf-{suffix}"),
    )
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
    post_raw(state, Some(token), csrf, uri, &body.to_string()).await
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

/// Snapshot every state class the calculations must leave unchanged.
async fn row_counts(state: &Arc<AppState>) -> Value {
    let conn = state.pool.get().await.unwrap();
    let row = conn
        .query_one(
            "SELECT (SELECT count(*) FROM custom_cbl_lists),
                (SELECT count(*) FROM custom_cbl_entries),
                (SELECT count(*) FROM custom_cbl_overlap_decisions),
                (SELECT count(*) FROM dependencies),
                (SELECT count(*) FROM reading_orders),
                (SELECT count(*) FROM continuity_plans),
                (SELECT count(*) FROM reading_plan_sources),
                (SELECT count(*) FROM cbl_adoption_receipts),
                (SELECT count(*) FROM threads), (SELECT count(*) FROM issues),
                (SELECT count(*) FROM sessions), (SELECT count(*) FROM snapshots),
                (SELECT count(*) FROM collection_exclusions)",
            &[],
        )
        .await
        .unwrap();
    json!({"lists": row.get::<_, i64>(0), "entries": row.get::<_, i64>(1),
        "overlap_decisions": row.get::<_, i64>(2), "dependencies": row.get::<_, i64>(3),
        "reading_orders": row.get::<_, i64>(4), "plans": row.get::<_, i64>(5),
        "plan_sources": row.get::<_, i64>(6), "receipts": row.get::<_, i64>(7),
        "threads": row.get::<_, i64>(8), "issues": row.get::<_, i64>(9),
        "sessions": row.get::<_, i64>(10), "snapshots": row.get::<_, i64>(11),
        "exclusions": row.get::<_, i64>(12)})
}

/// Beta #1 precedes Alpha #1/#2 in the source. Alpha #2 supports a loose-list
/// hold case; Ghost remains importable but unresolved in every reader's library.
async fn seed_scenario(state: &Arc<AppState>, user_id: i32) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (40, 'cbl-v2-plan-preview', 'rev-40', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (40, 40, 'DC/Overlap/Overlap.cbl', 'Overlap Event', 4, 'h-ov', 'rev-40', TRUE, NOW(), NOW()),
               (41, 40, 'DC/Inactive.cbl', 'Inactive', 0, 'h-off', 'rev-40', FALSE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (40, 'comicvine', 'issue', '4000-beta1', '{{}}', NOW(), NOW()),
               (41, 'comicvine', 'issue', '4000-alpha1', '{{}}', NOW(), NOW()),
               (42, 'comicvine', 'series', '4050-1000', '{{"start_year":1999}}', NOW(), NOW()),
               (43, 'comicvine', 'series', '4050-2000', '{{}}', NOW(), NOW()),
               (44, 'comicvine', 'issue', '4000-ghost', '{{}}', NOW(), NOW()),
               (45, 'comicvine', 'issue', '4000-alpha2', '{{}}', NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, position, series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES (40, 40, 1, 'Beta', '1', 2001, 2001, 40, 43, NOW()),
               (41, 40, 2, 'Alpha', '1', NULL, 1999, 41, 42, NOW()),
               (42, 40, 3, 'Alpha', '2', NULL, 1999, 45, 42, NOW()),
               (43, 40, 4, 'Ghost', '1', 2010, 2010, 44, NULL, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES (940, {user_id}, 'Alpha', 2, 90, 'active', 2, 'in_progress', NOW()),
               (941, {user_id}, 'Beta', 1, 91, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9401, 940, '1', 1, 'unread', NOW()), (9402, 940, '2', 2, 'unread', NOW()),
               (9411, 941, '1', 1, 'unread', NOW());
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (940, 42, 'confirmed', 'test', NOW(), NOW()), (941, 43, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES (9401, 41, 'confirmed', 'test', '{{}}', NOW(), NOW()),
               (9402, 45, 'confirmed', 'test', '{{}}', NOW(), NOW()),
               (9411, 40, 'confirmed', 'test', '{{}}', NOW(), NOW());
    "#)).await.unwrap();
}

#[tokio::test]
async fn plan_adoption_matches_canonical_plan_and_is_repeatable_read_only() {
    let (state, token, csrf, _owner, _guard) = setup().await;
    let before = row_counts(&state).await;
    let (status, preview) = get(&state, &token, "/api/v2/cblSources/40/adoptionPreview").await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let empty = json!({"series_decisions": {}, "entry_decisions": {}});
    let (status, first) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        empty.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first, preview);
    let (status, second) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        empty,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(first, second, "identical plans must be repeatable");

    let choices = json!({"series_decisions": {}, "entry_decisions": {"40": false}});
    let (status, canonical) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl/40/adoption-plan",
        choices.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{canonical}");
    let (status, planned) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        choices,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{planned}");
    assert_eq!(
        planned, canonical,
        "v2 must reuse the canonical decision evaluator"
    );
    assert_eq!(planned["entries"][0]["adoption_decision"], "excluded");
    assert_eq!(planned["summary"]["excluded_positions"], json!([1]));
    assert_eq!(before, row_counts(&state).await);
}

#[tokio::test]
async fn graph_strict_overlap_matches_canonical_evaluator_and_mutates_nothing() {
    let (state, token, csrf, _owner, _guard) = setup().await;
    let before = row_counts(&state).await;
    let request = json!({"included_positions": [1, 2]});
    let (status, canonical) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl/40/reading-graph-preview",
        request.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{canonical}");
    let (status, first) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        request.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first, canonical);
    assert_eq!(first["rollable_issue_ids"], json!([9411]), "{first}");
    assert_eq!(first["waiting_issue_ids"], json!([9401]), "{first}");
    let alpha = first["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["issue_id"] == 9401)
        .unwrap();
    assert_eq!(alpha["blockers"][0]["kind"], "strict_order");
    assert_eq!(first["overlaps"].as_array().unwrap().len(), 1, "{first}");
    let (status, second) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        request,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(first, second);

    let overlap_id = first["overlaps"][0]["overlap_id"].clone();
    let (status, answered) = post_json(&state, &token, &csrf, "/api/v2/cblSources/40:previewReadingGraph",
        json!({"included_positions": [1, 2], "overlap_choices": [{"overlap_id": overlap_id, "choice": "continue_series"}]})).await;
    assert_eq!(status, StatusCode::OK, "{answered}");
    assert_eq!(answered["rollable_issue_ids"], json!([9401, 9411]));
    assert_eq!(answered["waiting_issue_ids"], json!([]));
    assert_eq!(before, row_counts(&state).await);
}

#[tokio::test]
async fn graph_loose_hold_prerequisite_and_cross_user_cases_match_canonical_evaluator() {
    let (state, token, csrf, owner, _guard) = setup().await;
    let (other, other_csrf) = register(&state, "cbl-plan-other").await;
    let other_id = me_id(&state, &other).await;
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(r#"
        INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
        VALUES (500, {other_id}, 'Other reader list', 'strict', NOW(), NOW()),
               (501, {owner}, 'Loose hold list', 'loose', NOW(), NOW());
        INSERT INTO custom_cbl_entries (list_id, issue_id, position, gate, skipped, created_at)
        VALUES (501, 9411, 1, 'none', FALSE, NOW()), (501, 9401, 2, 'hold', FALSE, NOW()),
               (501, 9402, 3, 'none', FALSE, NOW());
        INSERT INTO dependencies (id, created_at, source_issue_id, target_issue_id, origin, classification, provenance)
        VALUES (500, NOW(), 9411, 9401, 'reader', 'A', 'v2 preview parity');
    "#)).await.unwrap();
    drop(conn);
    let before = row_counts(&state).await;
    let request = json!({"included_positions": [1, 2, 3], "target_list_id": 501});
    let (status, canonical) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v1/issue-identity/cbl/40/reading-graph-preview",
        request.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{canonical}");
    let (status, graph) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        request,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph, canonical);
    assert_eq!(
        graph["overlaps"],
        json!([]),
        "loose mode derives no cross-series strict overlap"
    );
    assert_eq!(graph["rollable_issue_ids"], json!([9411]), "{graph}");
    assert_eq!(graph["waiting_issue_ids"], json!([9401, 9402]), "{graph}");
    let alpha = graph["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["issue_id"] == 9401)
        .unwrap();
    let blockers = alpha["blockers"].as_array().unwrap();
    for kind in ["hold", "prerequisite"] {
        assert!(
            blockers.iter().any(|blocker| blocker["kind"] == kind),
            "missing {kind}: {graph}"
        );
    }
    assert!(
        !blockers
            .iter()
            .any(|blocker| blocker["kind"] == "strict_order"),
        "{graph}"
    );
    let prerequisite = blockers
        .iter()
        .find(|blocker| blocker["kind"] == "prerequisite")
        .unwrap();
    assert_eq!(prerequisite["waiting_on_issue_ids"], json!([9411]));

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        json!({"included_positions": [1, 2], "target_list_id": 500}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "foreign target list: {body}");
    let (status, body) = post_json(
        &state,
        &other,
        &other_csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        json!({"included_positions": [1, 2]}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["detail"]["code"], "unresolved_source_position");
    let (status, foreign_plan) = post_json(
        &state,
        &other,
        &other_csrf,
        "/api/v2/cblSources/40:planAdoption",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{foreign_plan}");
    assert!(foreign_plan["entries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["resolved_issue_id"].is_null()));
    assert_eq!(before, row_counts(&state).await);
}

#[tokio::test]
async fn refreshed_calculations_replace_stale_fingerprints_and_old_commit_conflicts() {
    let (state, token, csrf, _owner, _guard) = setup().await;
    let before = row_counts(&state).await;
    let (status, stale) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stale}");
    let conn = state.pool.get().await.unwrap();
    conn.execute("UPDATE cbl_source_lists SET content_hash = 'h-ov-2', revision_sha = 'rev-41' WHERE id = 40", &[]).await.unwrap();
    drop(conn);
    let (status, plan) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert_eq!(plan["source"]["content_hash"], "h-ov-2");
    assert_eq!(plan["source"]["revision_sha"], "rev-41");
    let (status, graph) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:previewReadingGraph",
        json!({"included_positions": [1, 2]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["content_hash"], "h-ov-2");
    assert_eq!(graph["revision_sha"], "rev-41");
    let (status, conflict) = post_json(&state, &token, &csrf, "/api/v2/reading-lists/40/adoption-commits",
        json!({"entry_decisions": {}, "series_decisions": [], "series_overrides": [],
               "content_hash": stale["source"]["content_hash"], "revision_sha": stale["source"]["revision_sha"]})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict}");
    assert_eq!(conflict["detail"]["code"], "stale_preview");
    assert_eq!(before, row_counts(&state).await);
}

#[tokio::test]
async fn custom_methods_preserve_auth_validation_and_route_errors() {
    let (state, token, csrf, _owner, _guard) = setup().await;
    let (status, body) = post_raw(
        &state,
        None,
        &csrf,
        "/api/v2/cblSources/40:planAdoption",
        "{}",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    for (uri, raw) in [
        ("/api/v2/cblSources/abc:planAdoption", "{}"),
        ("/api/v2/cblSources/40:planAdoption", "{not json"),
        ("/api/v2/cblSources/abc:previewReadingGraph", "{}"),
    ] {
        let (status, body) = post_raw(&state, Some(&token), &csrf, uri, raw).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {body}");
        assert_eq!(body, json!({"detail": "Validation failed"}), "{uri}");
    }
    for id in ["999999", "41", "99999999999"] {
        let (status, body) = post_json(
            &state,
            &token,
            &csrf,
            &format!("/api/v2/cblSources/{id}:planAdoption"),
            json!({}),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{id}: {body}");
    }
    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/cblSources/40:unknown",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = post_json(&state, &token, &csrf, "/api/v2/cblSources/40", json!({})).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body}");
}
