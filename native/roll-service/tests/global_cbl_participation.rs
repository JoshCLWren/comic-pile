#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6202 participation regressions: a definition never falls back to another
//! reader's issues or personal state, and a source revision updates the same
//! global definition instead of creating a second identity.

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

fn app_state(url: String) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ))
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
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
                        "password": "correct-horse-battery"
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
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("csrf cookie")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 128 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username=$1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

fn authed(method: &str, uri: &str, token: &str, csrf: &str) -> Request<Body> {
    authed_json(method, uri, token, csrf, None)
}

fn authed_json(
    method: &str,
    uri: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    match body {
        Some(value) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(value.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 128 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn adoption_never_falls_back_to_the_authors_issue_or_personal_state() {
    let state = app_state(test_support::database_url().await);
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (_owner_token, _owner_csrf, owner_id) =
        register_user(&state, &format!("leak-owner-{suffix}")).await;
    let (reader_token, reader_csrf, reader_id) =
        register_user(&state, &format!("leak-reader-{suffix}")).await;
    assert_eq!((owner_id, reader_id), (1, 2));

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO external_identities
           (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
         VALUES (930001, 'comicvine', 'issue', 'leak-1', 'https://example.invalid/l1', '{}'::json, NOW(), NOW()),
                (930002, 'comicvine', 'issue', 'leak-2', 'https://example.invalid/l2', '{}'::json, NOW(), NOW());
         INSERT INTO threads
           (id, user_id, title, format, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (700101, 1, 'Author private', 'single', 2, 11, 'active', '[]'::json, false, false, false, NOW()),
                (700201, 2, 'Reader private', 'single', 1, 22, 'active', '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
         VALUES (700101, 700101, '1', 'read', '2026-08-08T00:00:00Z', NOW(), 1),
                (700102, 700101, '2', 'unread', NULL, NOW(), 2),
                (700201, 700201, '1', 'unread', NULL, NOW(), 1);
         INSERT INTO issue_external_identity_mappings
           (id, issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         VALUES (700101, 700101, 930001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (700102, 700102, 930002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (700201, 700201, 930002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json);
         INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
         VALUES (700001, 1, 'Author private list', 'only the author can map entry 1', 'loose', NOW(), NOW());
         INSERT INTO custom_cbl_entries
           (id, list_id, issue_id, position, created_at, is_checkpoint,
            checkpoint_target_issue_ids, gate, skipped)
         VALUES (700001, 700001, 700101, 1, NOW(), true, '[]'::json, 'none', false),
                (700002, 700001, 700102, 2, NOW(), true, '[700101]'::json, 'after_previous', true);"
    )
    .await
    .unwrap();
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    let key: String = conn
        .query_one(
            "SELECT definition_key FROM global_cbl_lists WHERE name='Author private list'",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    let (status, body) = send(
        &state,
        authed(
            "POST",
            &format!("/api/v2/cbl/definitions/{key}/adoption"),
            &reader_token,
            &reader_csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let participation_id: i32 = conn
        .query_one(
            "SELECT id FROM custom_cbl_lists WHERE user_id=$1 AND name='Author private list'",
            &[&reader_id],
        )
        .await
        .unwrap()
        .get(0);
    let entries: Vec<(i32, bool, serde_json::Value)> = conn
        .query(
            "SELECT issue_id, skipped, checkpoint_target_issue_ids
             FROM custom_cbl_entries WHERE list_id=$1 ORDER BY position",
            &[&participation_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        entries.iter().map(|entry| entry.0).collect::<Vec<_>>(),
        vec![700201],
        "the author's issues must never become the adopter's entries"
    );
    assert!(entries.iter().all(|entry| !entry.1));
    assert_eq!(entries[0].2, json!([]));
    let pending: Vec<String> = conn
        .query(
            "SELECT p.identity_key FROM global_cbl_reader_pending_entries p
             JOIN global_cbl_lists g ON g.id=p.global_list_id
             WHERE p.user_id=$1 AND g.definition_key=$2 ORDER BY p.position",
            &[&reader_id, &key],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        pending,
        vec!["ext:930001".to_string()],
        "unresolved authored entry stays a durable reader-specific reference"
    );

    let (status, detail) = send(
        &state,
        authed(
            "GET",
            &format!("/api/v2/reading-lists/{participation_id}"),
            &reader_token,
            &reader_csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    let visible: Vec<i32> = detail["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["issue_id"].as_i64().unwrap() as i32)
        .collect();
    assert_eq!(visible, vec![700201], "no author issue may be exposed");
}

#[tokio::test]
async fn source_revision_updates_the_same_global_definition() {
    let state = app_state(test_support::database_url().await);
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (_token, _csrf, owner_id) =
        register_user(&state, &format!("source-refresh-{suffix}")).await;
    assert_eq!(owner_id, 1);

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
         VALUES (800001, 'https://example.invalid/refresh', 'rev-1', NOW(), NOW(), NOW());
         INSERT INTO cbl_source_lists
           (id, source_id, source_path, name, declared_issue_count, content_hash,
            revision_sha, active, created_at, updated_at)
         VALUES (800001, 800001, 'lists/refresh.xml', 'Refresh source', 1,
                 'hash-1', 'rev-1', true, NOW(), NOW());
         INSERT INTO external_identities
           (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
         VALUES (940001, 'comicvine', 'issue', 'refresh-1', 'https://example.invalid/r1', '{}'::json, NOW(), NOW());
         INSERT INTO threads
           (id, user_id, title, format, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (800101, 1, 'Refresh series', 'single', 1, 11, 'active', '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
         VALUES (800101, 800101, '1', 'unread', NULL, NOW(), 1);
         INSERT INTO issue_external_identity_mappings
           (id, issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         VALUES (800101, 800101, 940001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json);
         INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
         VALUES (800001, 1, 'Refresh list', 'source-backed', 'loose', NOW(), NOW());
         INSERT INTO custom_cbl_entries
           (id, list_id, issue_id, position, created_at, is_checkpoint,
            checkpoint_target_issue_ids, gate)
         VALUES (800001, 800001, 800101, 1, NOW(), false, '[]'::json, 'none');
         INSERT INTO custom_cbl_source_links
           (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
            source_content_hash, created_at, updated_at, list_version)
         VALUES (800001, 1, 800001, 800001, 'rev-1', 'hash-1', NOW(), NOW(), 1);"
    )
    .await
    .unwrap();
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    let key: String = conn
        .query_one(
            "SELECT definition_key FROM global_cbl_lists WHERE source_list_id=800001",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(key, "source:800001");

    conn.execute(
        "SELECT public.refresh_global_cbl_source_definition(800001, 'rev-2', 'hash-2')",
        &[],
    )
    .await
    .unwrap();
    let row = conn
        .query_one(
            "SELECT (SELECT count(*)::int FROM global_cbl_lists WHERE source_list_id=800001),
                    g.revision, sl.source_revision_sha, sl.source_content_hash
             FROM global_cbl_lists g
             JOIN global_cbl_source_links sl ON sl.global_list_id=g.id
             WHERE g.definition_key=$1",
            &[&key],
        )
        .await
        .unwrap();
    assert_eq!(
        row.get::<_, i32>(0),
        1,
        "revision must not fork the identity"
    );
    assert_eq!(row.get::<_, i32>(1), 2);
    assert_eq!(row.get::<_, String>(2), "rev-2");
    assert_eq!(row.get::<_, String>(3), "hash-2");

    conn.execute(
        "SELECT public.refresh_global_cbl_source_definition(800001, 'rev-2', 'hash-2')",
        &[],
    )
    .await
    .unwrap();
    let revision: i32 = conn
        .query_one(
            "SELECT revision FROM global_cbl_lists WHERE definition_key=$1",
            &[&key],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(revision, 2, "an unchanged source revision is idempotent");
}

#[tokio::test]
async fn adopted_participation_list_cannot_be_mutated_via_reading_list_routes() {
    let state = app_state(test_support::database_url().await);
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (owner_token, owner_csrf, _owner_id) =
        register_user(&state, &format!("guard-owner-{suffix}")).await;
    let (reader_token, reader_csrf, reader_id) =
        register_user(&state, &format!("guard-reader-{suffix}")).await;

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO external_identities
           (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
         VALUES (940001, 'comicvine', 'issue', 'guard-1', 'https://example.invalid/g1', '{}'::json, NOW(), NOW());
         INSERT INTO threads
           (id, user_id, title, format, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (710101, 1, 'Owner guard', 'single', 1, 11, 'active', '[]'::json, false, false, false, NOW()),
                (710201, 2, 'Reader guard', 'single', 1, 22, 'active', '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
         VALUES (710101, 710101, '1', 'unread', NULL, NOW(), 1),
                (710201, 710201, '1', 'unread', NULL, NOW(), 1);
         INSERT INTO issue_external_identity_mappings
           (id, issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         VALUES (710101, 710101, 940001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (710201, 710201, 940001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json);
         INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
         VALUES (710001, 1, 'Guarded list', 'participation must not diverge', 'loose', NOW(), NOW());
         INSERT INTO custom_cbl_entries
           (id, list_id, issue_id, position, created_at, is_checkpoint,
            checkpoint_target_issue_ids, gate, skipped)
         VALUES (710001, 710001, 710101, 1, NOW(), false, '[]'::json, 'none', false);",
    )
    .await
    .unwrap();
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    let key: String = conn
        .query_one(
            "SELECT definition_key FROM global_cbl_lists WHERE name='Guarded list'",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    let (status, body) = send(
        &state,
        authed(
            "POST",
            &format!("/api/v2/cbl/definitions/{key}/adoption"),
            &reader_token,
            &reader_csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let participation_id: i32 = conn
        .query_one(
            "SELECT id FROM custom_cbl_lists WHERE user_id=$1 AND name='Guarded list'",
            &[&reader_id],
        )
        .await
        .unwrap()
        .get(0);

    let (status, body) = send(
        &state,
        authed_json(
            "PUT",
            &format!("/api/v2/reading-lists/{participation_id}"),
            &reader_token,
            &reader_csrf,
            Some(json!({
                "name": "Diverged copy",
                "description": "should be rejected",
                "mode": "strict",
                "issue_ids": [710201]
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");

    let (status, body) = send(
        &state,
        authed(
            "DELETE",
            &format!("/api/v2/reading-lists/{participation_id}"),
            &reader_token,
            &reader_csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");

    let (name, mode): (String, String) = conn
        .query_one(
            "SELECT name, mode FROM custom_cbl_lists WHERE id=$1",
            &[&participation_id],
        )
        .await
        .unwrap()
        .get::<_, (String, String)>((0, 1));
    let row = conn
        .query_one(
            "SELECT name, mode FROM custom_cbl_lists WHERE id=$1",
            &[&participation_id],
        )
        .await
        .unwrap();
    let name: String = row.get(0);
    let mode: String = row.get(1);
    assert_eq!(name, "Guarded list");
    assert_eq!(mode, "loose");
    let adoption_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM global_cbl_adoptions WHERE legacy_list_id=$1)",
            &[&participation_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(adoption_exists, "rejected mutations must not remove adoption");
    let _ = (owner_token, owner_csrf);
}
