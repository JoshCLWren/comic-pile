#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed participation-projection regressions for global CBL adoptions
//! (#6288).
//!
//! Adoption maps ordered definition entries to the reader's own issues and
//! records unresolved entries as durable reader-specific pending references,
//! without marking issues read/unread, changing ratings, resetting queues, or
//! editing another reader's graph. Definition edits propagate authored fields
//! while preserving each reader's personal skipped/overlap state.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PASSWORD: &str = "correct-horse-battery";
type Auth = (String, String, i32);

async fn setup() -> (
    Arc<AppState>,
    Auth,
    Auth,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;

    // Register both readers first so seeded threads/issues reference real ids.
    let author = register_user(&state, "gcp-user").await;
    let reader = register_user(&state, "gcp-reader").await;
    seed_rest(&state, author.2, reader.2).await;
    (state, author, reader, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> Auth {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", format!("198.51.100.{}", rand_id()))
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": PASSWORD,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|rest| rest.split(';').next())
        .expect("csrf cookie")
        .to_string();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_string();
    let conn = state.pool.get().await.unwrap();
    let id = conn
        .query_one(
            "SELECT id FROM public.users WHERE username=$1",
            &[&username],
        )
        .await
        .unwrap()
        .get::<_, i32>(0);
    (token, csrf, id)
}

fn rand_id() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT: AtomicU16 = AtomicU16::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Seed both readers' graphs plus one source-backed definition.
async fn seed_rest(state: &Arc<AppState>, author_id: i32, reader_id: i32) {
    let conn = state.pool.get().await.unwrap();
    let sql = r#"
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES
          (100, {author_id}, 'T-author', 'Comic', 0, 1, 'active', NOW(), 3),
          (101, {reader_id}, 'T-reader', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES
          (1000, 100, '1', 1, 'unread', NULL, NOW()),
          (1001, 100, '2', 2, 'unread', NULL, NOW()),
          (1002, 100, '3', 3, 'unread', NULL, NOW()),
          (2000, 101, '1', 1, 'unread', NULL, NOW());
        INSERT INTO public.cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (10, 'JoshCLWren/CBL-ReadingLists', 'rev-a', NOW(), NOW(), NOW());
        INSERT INTO public.cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES (500, 10, 'Marvel/X.cbl', 'X Event', 3, 'hash-x', 'rev-a', TRUE, NOW(), NOW());
        INSERT INTO public.external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (9001, 'comicvine', 'issue', 'cv-9001', '{}'::json, NOW(), NOW()),
          (9002, 'comicvine', 'series', 'cv-s-9002', '{}'::json, NOW(), NOW());
        INSERT INTO public.issue_external_identity_mappings
          (id, issue_id, external_identity_id, status, evidence_source, confidence,
           created_at, updated_at, evidence_json)
        VALUES
          (9500, 1000, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json),
          (9501, 2000, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json),
          (9502, 1001, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
        INSERT INTO public.global_cbl_definitions
          (definition_key, name, description, mode, authority_user_id,
           source_cbl_source_list_id, source_revision_sha, source_content_hash, created_at, updated_at)
        VALUES
          ('source_list:500', 'X Event', 'source-backed', 'loose', {author_id}, 500, 'rev-a', 'hash-x', NOW(), NOW());
        INSERT INTO public.global_cbl_definition_source_links
          (definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at)
        VALUES (1, 500, 'rev-a', 'hash-x', NOW());
        INSERT INTO public.global_cbl_definition_entries
          (definition_id, position, issue_id, external_issue_identity_id, is_checkpoint,
           checkpoint_target_issue_ids, gate, created_at)
        VALUES
          (1, 1, 1000, 9001, false, '[]'::json, 'none', NOW()),
          (1, 2, NULL, NULL, true, '[]'::json, 'hold', NOW()),
          (1, 3, 1002, NULL, false, '[]'::json, 'none', NOW());
        INSERT INTO public.global_cbl_definition_unresolved_references
          (definition_id, position, external_issue_identity_id, external_series_identity_id,
           series_name, issue_number, volume_year, publication_year, evidence_json, created_at)
        VALUES
          (1, 2, NULL, 9002, 'X-Men', '2', 2019, 2019, '{}'::jsonb, NOW());
    "#
    .replace("{author_id}", &author_id.to_string())
    .replace("{reader_id}", &reader_id.to_string());
    conn.batch_execute(&sql).await.unwrap();
}

fn auth_request(auth: &Auth, method: &str, path: &str, body: Option<Value>) -> Request<Body> {
    let (token, csrf, _id) = auth;
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

async fn send(
    state: &Arc<AppState>,
    auth: &Auth,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(auth_request(auth, method, path, body))
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn adoption_projects_resolved_entries_and_pending_unresolved_references() {
    let (state, author, _reader, _guard) = setup().await;

    let (status, body) = send(
        &state,
        &author,
        "POST",
        "/api/v2/globalCblDefinitions/1/adoptions",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["participation"]["mapped_entry_count"], 2);
    assert_eq!(body["participation"]["unresolved_count"], 1);
    let list_id: i32 = body["adoption"]["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // The reader's personal list holds the mapped entries.
    let conn = state.pool.get().await.unwrap();
    let entries: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.custom_cbl_entries WHERE list_id=$1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        entries, 2,
        "resolved definition entries become personal entries"
    );

    // The unresolved entry is a durable reader-specific pending reference.
    let pending: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references
             WHERE custom_cbl_list_id=$1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        pending, 1,
        "unresolved entry becomes a pending reader reference"
    );
}

#[tokio::test]
async fn removing_adoption_undoes_participation_without_touching_the_definition() {
    let (state, author, _reader, _guard) = setup().await;

    let (status, body) = send(
        &state,
        &author,
        "POST",
        "/api/v2/globalCblDefinitions/1/adoptions",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let list_id: i32 = body["adoption"]["custom_cbl_list_id"].as_i64().unwrap() as i32;

    let (status, removed) = send(
        &state,
        &author,
        "DELETE",
        "/api/v2/globalCblDefinitions/1/adoptions",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(removed["removed"].as_bool().unwrap());

    // The reader's participation is undone.
    let conn = state.pool.get().await.unwrap();
    let entries: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.custom_cbl_entries WHERE list_id=$1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entries, 0, "personal entries removed on adoption removal");
    let pending: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references
             WHERE custom_cbl_list_id=$1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(pending, 0, "pending references removed on adoption removal");

    // The shared definition and its authored entries are untouched.
    let def_entries: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_entries WHERE definition_id=1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(def_entries, 3, "shared definition entries remain");
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions WHERE id=1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(def_count, 1, "canonical definition remains");
}

#[tokio::test]
async fn definition_edit_requires_authorship_and_fresh_revision() {
    let (state, author, reader, _guard) = setup().await;

    // A non-author edit fails with 403.
    let (status, _) = send(
        &state,
        &reader,
        "PATCH",
        "/api/v2/globalCblDefinitions/1",
        Some(json!({"name": "Hacked", "expected_revision": "anything"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // An author edit with a stale revision fails with 409.
    let (status, _) = send(
        &state,
        &author,
        "PATCH",
        "/api/v2/globalCblDefinitions/1",
        Some(json!({"name": "Renamed", "expected_revision": "stale-revision"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Both readers adopt before the edit so propagation covers adopters.
    for auth in [&author, &reader] {
        let (status, _) = send(
            &state,
            auth,
            "POST",
            "/api/v2/globalCblDefinitions/1/adoptions",
            Some(json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }

    // Simulate an authored order/checkpoint/gate change (as a source sync would
    // write) while the readers' personal state stays personal.
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "UPDATE public.global_cbl_definition_entries
         SET position = CASE WHEN position = 1 THEN -1 ELSE 1 END,
             gate = CASE WHEN position = 1 THEN 'hold' ELSE gate END,
             is_checkpoint = CASE WHEN position = 1 THEN TRUE ELSE is_checkpoint END
         WHERE definition_id = 1;
         UPDATE public.global_cbl_definition_entries
         SET position = 2 WHERE definition_id = 1 AND position = -1;",
    )
    .await
    .unwrap();

    let author_list_id: i32 = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM public.global_cbl_definition_adoptions
             WHERE definition_id = 1 AND user_id = $1",
            &[&author.2],
        )
        .await
        .unwrap()
        .get(0);
    let reader_list_id: i32 = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM public.global_cbl_definition_adoptions
             WHERE definition_id = 1 AND user_id = $1",
            &[&reader.2],
        )
        .await
        .unwrap()
        .get(0);
    // Personal state: a skipped entry and a personal overlap decision.
    conn.batch_execute(&format!(
        "UPDATE public.custom_cbl_entries SET skipped = TRUE
           WHERE list_id = {reader_list_id} AND issue_id = 2000;
         INSERT INTO public.custom_cbl_overlap_decisions
           (user_id, list_id, continuing_external_identity_id,
            waiting_external_identity_id, created_at, updated_at)
         VALUES ({}, {reader_list_id}, 9001, 9002, NOW(), NOW());",
        reader.2
    ))
    .await
    .unwrap();

    // Fetch the current revision after the authored change.
    let (status, detail) = send(
        &state,
        &author,
        "GET",
        "/api/v2/globalCblDefinitions/1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let revision: String = detail["revision"].as_str().unwrap().to_string();

    // Author edits with the fresh revision: 200, authored fields propagated.
    let (status, updated) = send(
        &state,
        &author,
        "PATCH",
        "/api/v2/globalCblDefinitions/1",
        Some(json!({
            "name": "Renamed X Event",
            "mode": "strict",
            "expected_revision": revision
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"].as_str().unwrap(), "Renamed X Event");
    assert_eq!(updated["mode"].as_str().unwrap(), "strict");
    assert_ne!(
        updated["revision"].as_str().unwrap(),
        revision,
        "revision must advance on edit"
    );

    // Both adopters' lists take the authored name and mode.
    for list_id in [author_list_id, reader_list_id] {
        let list = conn
            .query_one(
                "SELECT name, mode FROM public.custom_cbl_lists WHERE id = $1",
                &[&list_id],
            )
            .await
            .unwrap();
        assert_eq!(list.get::<_, String>(0), "Renamed X Event");
        assert_eq!(list.get::<_, String>(1), "strict");
    }

    // Authored order, checkpoint and gate reach the reader's participation while
    // the personal skipped flag and overlap decision survive untouched.
    let entry = conn
        .query_one(
            "SELECT position, gate, is_checkpoint, skipped
             FROM public.custom_cbl_entries
             WHERE list_id = $1 AND issue_id = 2000",
            &[&reader_list_id],
        )
        .await
        .unwrap();
    assert_eq!(entry.get::<_, i32>(0), 2, "authored order propagated");
    assert_eq!(
        entry.get::<_, String>(1),
        "hold",
        "authored gate propagated"
    );
    assert!(entry.get::<_, bool>(2), "authored checkpoint propagated");
    assert!(entry.get::<_, bool>(3), "personal skipped flag preserved");

    let overlap_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.custom_cbl_overlap_decisions WHERE list_id = $1",
            &[&reader_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(overlap_count, 1, "personal overlap decision preserved");

    // The other adopter's personal skipped flag is never invented.
    let author_skipped: bool = conn
        .query_one(
            "SELECT skipped FROM public.custom_cbl_entries
             WHERE list_id = $1 AND issue_id = 1000",
            &[&author_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !author_skipped,
        "propagation never skips another reader's entry"
    );

    // The reader's adoption survives the edit.
    let (status, detail) = send(
        &state,
        &reader,
        "GET",
        "/api/v2/globalCblDefinitions/1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!detail["my_adoption"].is_null());
    assert_eq!(detail["name"].as_str().unwrap(), "Renamed X Event");
}
