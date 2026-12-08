#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed participation-projection regressions for global CBL adoptions
//! (#6288).
//!
//! Adoption maps ordered definition entries to the reader's own issues and
//! records unresolved entries as durable reader-specific pending references,
//! without marking issues read/unread, changing ratings, resetting queues, or
//! editing another reader's graph.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const PASSWORD: &str = "correct-horse-battery";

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
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;

    // Register the reader first so the seeded threads/issues reference the
    // actual registered user id.
    let (token, csrf, user_id) = register_user(&state, "gcp-user").await;
    seed_rest(&state, user_id).await;
    (state, token, csrf, user_id, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", "198.51.100.10")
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

/// Seed everything except the reader row (created by register above).
async fn seed_rest(state: &Arc<AppState>, user_id: i32) {
    let conn = state.pool.get().await.unwrap();
    let sql = r#"
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, {user_id}, 'T', 'Comic', 0, 1, 'active', NOW(), 3);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES
          (1000, 100, '1', 1, 'unread', NULL, NOW()),
          (1001, 100, '2', 2, 'unread', NULL, NOW()),
          (1002, 100, '3', 3, 'unread', NULL, NOW());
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
          (9501, 1001, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
        INSERT INTO public.global_cbl_definitions
          (definition_key, name, description, mode, authority_user_id,
           source_cbl_source_list_id, source_revision_sha, source_content_hash, created_at, updated_at)
        VALUES
          ('source_list:500', 'X Event', 'source-backed', 'loose', {user_id}, 500, 'rev-a', 'hash-x', NOW(), NOW());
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
    .replace("{user_id}", &user_id.to_string());
    conn.batch_execute(&sql).await.unwrap();
}

fn auth_request(
    token: &str,
    csrf: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Request<Body> {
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

#[tokio::test]
async fn adoption_projects_resolved_entries_and_pending_unresolved_references() {
    let (state, token, csrf, _user_id, _guard) = setup().await;
    let router = comicpile_roll_service::router(state.clone());

    // Snapshot the reading state adoption must never touch: read markers,
    // ratings and queue position.
    let conn = state.pool.get().await.unwrap();
    let issues_before: Vec<(i32, String, Option<String>)> = conn
        .query(
            "SELECT id, status, read_at::text FROM public.issues
             WHERE thread_id = 100 ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    let thread_before: (i32, i32, String, Option<f64>) = {
        let row = conn
            .query_one(
                "SELECT queue_position, issues_remaining, status, last_rating
                 FROM public.threads WHERE id = 100",
                &[],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1), row.get(2), row.get(3))
    };
    let events_before: i64 = conn
        .query_one("SELECT count(*) FROM public.events", &[])
        .await
        .unwrap()
        .get(0);
    drop(conn);

    let response = router
        .clone()
        .oneshot(auth_request(
            &token,
            &csrf,
            "POST",
            "/api/v2/globalCblDefinitions/1/adoptions",
            Some(json!({})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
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

    // Adoption never marked issues read or unread, changed ratings, or reset
    // a queue.
    let issues_after: Vec<(i32, String, Option<String>)> = conn
        .query(
            "SELECT id, status, read_at::text FROM public.issues
             WHERE thread_id = 100 ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(
        issues_before, issues_after,
        "adoption never marks issues read or unread"
    );
    let thread_after: (i32, i32, String, Option<f64>) = {
        let row = conn
            .query_one(
                "SELECT queue_position, issues_remaining, status, last_rating
                 FROM public.threads WHERE id = 100",
                &[],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1), row.get(2), row.get(3))
    };
    assert_eq!(
        thread_before, thread_after,
        "adoption never changes ratings or resets a queue"
    );
    let events_after: i64 = conn
        .query_one("SELECT count(*) FROM public.events", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        events_before, events_after,
        "adoption records no rating or queue events"
    );
}

#[tokio::test]
async fn removing_adoption_undoes_participation_without_touching_the_definition() {
    let (state, token, csrf, _user_id, _guard) = setup().await;
    let router = comicpile_roll_service::router(state.clone());

    let response = router
        .clone()
        .oneshot(auth_request(
            &token,
            &csrf,
            "POST",
            "/api/v2/globalCblDefinitions/1/adoptions",
            Some(json!({})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let list_id: i32 = body["adoption"]["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // Remove the adoption.
    let response = router
        .clone()
        .oneshot(auth_request(
            &token,
            &csrf,
            "DELETE",
            "/api/v2/globalCblDefinitions/1/adoptions",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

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
