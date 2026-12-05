#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6202 shared-edit regressions: `issue:` keys, checkpoint targets and
//! unresolved references stay reader-specific after an authored edit.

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
async fn edited_issue_keys_and_checkpoint_targets_stay_reader_specific() {
    let state = app_state(test_support::database_url().await);
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (owner_token, owner_csrf, owner_id) =
        register_user(&state, &format!("edit-owner-{suffix}")).await;
    let (reader_token, reader_csrf, reader_id) =
        register_user(&state, &format!("edit-reader-{suffix}")).await;
    assert_eq!((owner_id, reader_id), (1, 2));

    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO external_identities
           (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
         VALUES (950001, 'comicvine', 'issue', 'edit-1', 'https://example.invalid/e1', '{}'::json, NOW(), NOW()),
                (950002, 'comicvine', 'issue', 'edit-2', 'https://example.invalid/e2', '{}'::json, NOW(), NOW()),
                (950003, 'comicvine', 'issue', 'edit-3', 'https://example.invalid/e3', '{}'::json, NOW(), NOW());
         INSERT INTO threads
           (id, user_id, title, format, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (710101, 1, 'Author edit', 'single', 2, 11, 'active', '[]'::json, false, false, false, NOW()),
                (710201, 2, 'Reader edit', 'single', 2, 22, 'active', '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
         VALUES (710101, 710101, '1', 'unread', NULL, NOW(), 1),
                (710102, 710101, '2', 'unread', NULL, NOW(), 2),
                (710201, 710201, '1', 'unread', NULL, NOW(), 1),
                (710202, 710201, '2', 'unread', NULL, NOW(), 2);
         INSERT INTO issue_external_identity_mappings
           (id, issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         VALUES (710101, 710101, 950001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (710102, 710102, 950002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (710201, 710201, 950002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (710202, 710202, 950003, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json);
         INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
         VALUES (710001, 1, 'Editable saga', 'v1', 'loose', NOW(), NOW());
         INSERT INTO custom_cbl_entries
           (id, list_id, issue_id, position, created_at, is_checkpoint,
            checkpoint_target_issue_ids, gate, skipped)
         VALUES (710001, 710001, 710101, 1, NOW(), false, '[]'::json, 'none', false),
                (710002, 710001, 710102, 2, NOW(), true, '[710101]'::json, 'after_previous', false);"
    )
    .await
    .unwrap();
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    let key: String = conn
        .query_one(
            "SELECT definition_key FROM global_cbl_lists WHERE name='Editable saga'",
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
            "SELECT id FROM custom_cbl_lists WHERE user_id=$1 AND name='Editable saga'",
            &[&reader_id],
        )
        .await
        .unwrap()
        .get(0);

    let (status, body) = send(
        &state,
        authed_json(
            "PATCH",
            &format!("/api/v2/cbl/definitions/{key}"),
            &owner_token,
            &owner_csrf,
            Some(json!({
                "expected_revision": 1,
                "entries": [
                    {"position": 1, "identity_key": "ext:950002", "is_checkpoint": true, "gate": "none"},
                    {"position": 2, "identity_key": "issue:710101", "gate": "none"},
                    {"position": 3, "identity_key": "ext:950003", "is_checkpoint": true,
                     "checkpoint_targets": ["ext:950002"], "gate": "after_previous"}
                ]
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // The authored `issue:` key keeps a real legacy id in the shared definition
    // so it survives later edits and can resolve for the author.
    let global: Vec<(i32, String, Option<i32>, serde_json::Value)> = conn
        .query(
            "SELECT position, identity_key, legacy_issue_id, checkpoint_target_keys
             FROM global_cbl_entries
             WHERE global_list_id=(SELECT id FROM global_cbl_lists WHERE definition_key=$1)
             ORDER BY position",
            &[&key],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(global[1].0, 2);
    assert_eq!(global[1].1, "issue:710101");
    assert_eq!(
        global[1].2,
        Some(710101),
        "issue: keys persist legacy_issue_id"
    );
    assert_eq!(global[2].3, json!(["ext:950002"]));

    let entries: Vec<(i32, i32, bool, serde_json::Value)> = conn
        .query(
            "SELECT position, issue_id, skipped, checkpoint_target_issue_ids
             FROM custom_cbl_entries WHERE list_id=$1 ORDER BY position",
            &[&participation_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        entries
            .iter()
            .map(|entry| (entry.0, entry.1))
            .collect::<Vec<_>>(),
        vec![(1, 710201), (3, 710202)],
        "the reader only ever receives their own issues"
    );
    assert_eq!(
        entries[1].3,
        json!([710201]),
        "checkpoint targets remap to the adopter's issue"
    );
    assert!(entries.iter().all(|entry| !entry.2));
    let pending: Vec<(i32, String)> = conn
        .query(
            "SELECT p.position, p.identity_key FROM global_cbl_reader_pending_entries p
             JOIN global_cbl_lists g ON g.id=p.global_list_id
             WHERE p.user_id=$1 AND g.definition_key=$2 ORDER BY p.position",
            &[&reader_id, &key],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        pending,
        vec![(2, "issue:710101".to_string())],
        "an unresolvable authored entry remains a durable reader reference"
    );
}
