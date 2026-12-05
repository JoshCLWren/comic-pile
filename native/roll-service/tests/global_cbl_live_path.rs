#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6202 live-path regression: a global CBL adopted by a second reader becomes
//! a personal Reading List participation record, so the canonical execution
//! path stays the sole model while authored state remains shared.
//!
//! Covers the closure-critical acceptance cases that the additive definition
//! tests cannot: independent personal progress, live-lists visibility,
//! identity-mapped entries, shared edit propagation and adoption isolation.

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

async fn state() -> Arc<AppState> {
    let url = test_support::database_url().await;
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
    let status = response.status();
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
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    (token, csrf, user_id)
}

fn authed(method: &str, uri: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    match body {
        Some(payload) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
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
async fn adoption_materializes_a_personal_reading_list_from_the_global_definition() {
    let state = state().await;
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (owner_token, owner_csrf, owner_id) =
        register_user(&state, &format!("live-global-owner-{suffix}")).await;
    let (reader_token, reader_csrf, reader_id) =
        register_user(&state, &format!("live-global-reader-{suffix}")).await;
    assert_eq!((owner_id, reader_id), (1, 2));

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO cbl_sources
           (id, repository, revision_sha, synced_at, created_at, updated_at)
         VALUES (600001, 'https://example.invalid/live', 'rev-1', NOW(), NOW(), NOW());
         INSERT INTO cbl_source_lists
           (id, source_id, source_path, name, declared_issue_count, content_hash,
            revision_sha, active, created_at, updated_at)
         VALUES (600001, 600001, 'lists/live.xml', 'Shared source', 2,
                 'hash-1', 'rev-1', true, NOW(), NOW());
         INSERT INTO external_identities
           (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
         VALUES (910001, 'comicvine', 'issue', 'live-1', 'https://example.invalid/1', '{}'::json, NOW(), NOW()),
                (910002, 'comicvine', 'issue', 'live-2', 'https://example.invalid/2', '{}'::json, NOW(), NOW());
         INSERT INTO threads
           (id, user_id, title, format, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (600101, 1, 'Owner saga', 'single', 2, 11, 'active', '[]'::json, false, false, false, NOW()),
                (600201, 2, 'Reader saga', 'single', 2, 22, 'active', '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
         VALUES (600101, 600101, '1', 'read', '2026-03-03T00:00:00Z', NOW(), 1),
                (600102, 600101, '2', 'unread', NULL, NOW(), 2),
                (600201, 600201, '1', 'read', '2026-04-04T00:00:00Z', NOW(), 1),
                (600202, 600201, '2', 'unread', NULL, NOW(), 2);
         INSERT INTO issue_external_identity_mappings
           (id, issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         VALUES (600101, 600101, 910001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (600102, 600102, 910002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (600201, 600201, 910001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (600202, 600202, 910002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json);
         INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
         VALUES (600001, 1, 'Shared Saga', 'authored once', 'strict', NOW(), NOW());
         INSERT INTO custom_cbl_entries
           (id, list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate)
         VALUES (600001, 600001, 600101, 1, NOW(), false, '[]'::json, 'none'),
                (600002, 600001, 600102, 2, NOW(), true, '[600101]'::json, 'after_previous');
         INSERT INTO custom_cbl_source_links
           (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
            source_content_hash, created_at, updated_at, list_version)
         VALUES (600001, 1, 600001, 600001, 'rev-1', 'hash-1', NOW(), NOW(), 1);"
    )
    .await
    .unwrap();
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    let key: String = conn
        .query_one(
            "SELECT definition_key FROM global_cbl_lists WHERE source_list_id=600001",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    // Adoption creates a personal participation record and nothing else.
    let (status, body) = send(
        &state,
        authed(
            "POST",
            &format!("/api/v2/cbl/definitions/{key}/adoption"),
            &reader_token,
            &reader_csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let participation_id: i32 = conn
        .query_one(
            "SELECT id FROM custom_cbl_lists WHERE user_id=2 AND name='Shared Saga'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let mapped: Vec<i32> = conn
        .query(
            "SELECT e.issue_id FROM custom_cbl_entries e WHERE e.list_id=$1 ORDER BY e.position",
            &[&participation_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        mapped,
        vec![600201, 600202],
        "entries must be the reader's own issues"
    );

    // The live Reading List route now sees the adopted definition.
    let (status, lists) = send(
        &state,
        authed(
            "GET",
            "/api/v2/reading-lists",
            &reader_token,
            &reader_csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{lists:?}");
    assert!(
        lists
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == participation_id),
        "adopted global definition must appear in the live Reading List execution path"
    );
    let (status, detail) = send(
        &state,
        authed(
            "GET",
            &format!("/api/v2/reading-lists/{participation_id}"),
            &reader_token,
            &reader_csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    assert_eq!(detail["mode"], "strict");
    assert_eq!(detail["entries"].as_array().unwrap().len(), 2);

    // A personal hold is reader state: a shared edit must preserve it.
    conn.execute(
        "UPDATE custom_cbl_entries SET skipped=true
         WHERE list_id=$1 AND position=1",
        &[&participation_id],
    )
    .await
    .unwrap();

    // A shared authored edit propagates to the participation list without
    // touching the reader's read history.
    let (status, body) = send(
        &state,
        authed(
            "PATCH",
            &format!("/api/v2/cbl/definitions/{key}"),
            &owner_token,
            &owner_csrf,
            Some(json!({
                "expected_revision": 1,
                "name": "Shared Saga v2",
                "entries": [
                    {"position": 1, "identity_key": "ext:910001", "is_checkpoint": true, "gate": "none"},
                    {"position": 2, "identity_key": "ext:910002", "gate": "after_previous"}
                ]
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let row = conn
        .query_one(
            "SELECT l.name, e.is_checkpoint, e.gate, e.skipped
             FROM custom_cbl_lists l JOIN custom_cbl_entries e ON e.list_id=l.id
             WHERE l.id=$1 AND e.position=1",
            &[&participation_id],
        )
        .await
        .unwrap();
    let propagated = (
        row.get::<_, String>(0),
        row.get::<_, bool>(1),
        row.get::<_, String>(2),
        row.get::<_, bool>(3),
    );
    assert_eq!(propagated.0, "Shared Saga v2");
    assert!(propagated.1, "authored checkpoint must propagate");
    assert_eq!(propagated.2, "none");
    assert!(
        propagated.3,
        "a shared edit must not overwrite a reader's personal hold"
    );
    let row = conn
        .query_one(
            "SELECT status, read_at::text FROM issues WHERE id=600201",
            &[],
        )
        .await
        .unwrap();
    let read_state = (row.get::<_, String>(0), row.get::<_, Option<String>>(1));
    assert_eq!(read_state.0, "read");
    assert!(
        read_state.1.is_some(),
        "personal progress must survive shared edits"
    );

    // Removing this adoption deletes only this reader's participation list.
    let (status, _) = send(
        &state,
        authed(
            "DELETE",
            &format!("/api/v2/cbl/definitions/{key}/adoption"),
            &reader_token,
            &reader_csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let lists_left: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_lists WHERE id=$1",
            &[&participation_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(lists_left, 0);
    let definition_left: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_lists WHERE definition_key=$1",
            &[&key],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(definition_left, 1, "the shared definition must survive");
    let owner_list_left: i64 = conn
        .query_one("SELECT count(*) FROM custom_cbl_lists WHERE id=600001", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(owner_list_left, 1, "the other reader's list must survive");
    let row = conn
        .query_one(
            "SELECT status, read_at::text FROM issues WHERE id=600201",
            &[],
        )
        .await
        .unwrap();
    let read_after = (row.get::<_, String>(0), row.get::<_, Option<String>>(1));
    assert_eq!(
        read_after, read_state,
        "removal must not change personal history"
    );
}

#[tokio::test]
async fn custom_definition_is_adopted_not_cloned_and_migration_is_idempotent() {
    let state = state().await;
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (_owner_token, _owner_csrf, owner_id) =
        register_user(&state, &format!("custom-global-owner-{suffix}")).await;
    let (reader_token, reader_csrf, reader_id) =
        register_user(&state, &format!("custom-global-reader-{suffix}")).await;
    let (third_token, third_csrf, third_id) =
        register_user(&state, &format!("custom-global-third-{suffix}")).await;
    assert_eq!((owner_id, reader_id, third_id), (1, 2, 3));

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO external_identities
           (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
         VALUES (920001, 'comicvine', 'issue', 'custom-1', 'https://example.invalid/c1', '{}'::json, NOW(), NOW()),
                (920002, 'comicvine', 'issue', 'custom-2', 'https://example.invalid/c2', '{}'::json, NOW(), NOW());
         INSERT INTO threads
           (id, user_id, title, format, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (620101, 1, 'Owner custom', 'single', 2, 11, 'active', '[]'::json, false, false, false, NOW()),
                (620201, 2, 'Reader custom', 'single', 2, 22, 'active', '[]'::json, false, false, false, NOW()),
                (620301, 3, 'Third custom', 'single', 2, 33, 'active', '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
         VALUES (620101, 620101, '1', 'read', '2026-05-05T00:00:00Z', NOW(), 1),
                (620102, 620101, '2', 'unread', NULL, NOW(), 2),
                (620201, 620201, '1', 'read', '2026-06-06T00:00:00Z', NOW(), 1),
                (620202, 620201, '2', 'unread', NULL, NOW(), 2),
                (620301, 620301, '1', 'unread', NULL, NOW(), 1),
                (620302, 620301, '2', 'read', '2026-07-07T00:00:00Z', NOW(), 2);
         INSERT INTO issue_external_identity_mappings
           (id, issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         VALUES (620101, 620101, 920001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (620102, 620102, 920002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (620201, 620201, 920001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (620202, 620202, 920002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (620301, 620301, 920001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (620302, 620302, 920002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json);
         INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
         VALUES (620001, 1, 'Custom Saga', 'authored custom', 'loose', NOW(), NOW()),
                (620002, 2, 'Custom Saga', 'equivalent copy', 'loose', NOW(), NOW());
         INSERT INTO custom_cbl_entries
           (id, list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate)
         VALUES (620001, 620001, 620101, 1, NOW(), false, '[]'::json, 'none'),
                (620002, 620001, 620102, 2, NOW(), false, '[]'::json, 'none'),
                (620003, 620002, 620201, 1, NOW(), false, '[]'::json, 'none'),
                (620004, 620002, 620202, 2, NOW(), false, '[]'::json, 'none');"
    )
    .await
    .unwrap();
    // Retry the migration: it must be idempotent and choose user 1 regardless
    // of the higher list id inserted by the equivalent user 2 copy.
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    let rows: Vec<(String, i32)> = conn
        .query(
            "SELECT definition_key, author_user_id FROM global_cbl_lists
             WHERE definition_key LIKE 'custom:%' ORDER BY definition_key",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        rows.len(),
        1,
        "equivalent custom lists must collapse to one definition"
    );
    assert_eq!(
        rows[0].1, 1,
        "user 1 must be authoritative regardless of insertion order"
    );
    let key = rows[0].0.clone();

    for (token, csrf) in [(&reader_token, &reader_csrf), (&third_token, &third_csrf)] {
        let (status, body) = send(
            &state,
            authed(
                "POST",
                &format!("/api/v2/cbl/definitions/{key}/adoption"),
                token,
                csrf,
                None,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
    }
    let mapped: Vec<(i32, i32)> = conn
        .query(
            "SELECT l.user_id, count(e.id)::int
             FROM custom_cbl_lists l
             JOIN global_cbl_adoptions a ON a.legacy_list_id=l.id
             JOIN custom_cbl_entries e ON e.list_id=l.id
             GROUP BY l.user_id ORDER BY l.user_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        mapped.len(),
        3,
        "each reader keeps an independent participation list"
    );
    assert!(mapped.iter().all(|(_, count)| *count == 2));

    // A third re-migration after adoption must not duplicate definitions.
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    let definitions: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_lists WHERE definition_key LIKE 'custom:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(definitions, 1);
}
