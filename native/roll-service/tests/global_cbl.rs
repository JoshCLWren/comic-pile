#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6202 DB-backed regressions for global CBL definitions and adoptions.
//!
//! Proves user 1 precedence for equivalent definitions, preservation of
//! distinct same-name/customized lists and unresolved identities, idempotent
//! migration, independent reader adoption/progress, identity-level
//! reconciliation and trusted/revision-fenced global edits.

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

async fn count(conn: &tokio_postgres::Client, table: &str) -> i64 {
    conn.query_one(&format!("SELECT count(*) FROM public.{table}"), &[])
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn global_cbl_definitions_are_shared_and_participation_is_personal() {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let _guard = test_support::reset_for_test(&state).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (owner_token, owner_csrf, owner_id) =
        register_user(&state, &format!("global-cbl-owner-{suffix}")).await;
    let (reader_token, reader_csrf, reader_id) =
        register_user(&state, &format!("global-cbl-reader-{suffix}")).await;
    let (third_token, third_csrf, third_id) =
        register_user(&state, &format!("global-cbl-third-{suffix}")).await;
    assert_eq!(owner_id, 1, "first registered user must be user 1");

    let conn = state.pool.get().await.unwrap();
    // Source catalog + two confirmed canonical identities. The two source
    // lists below intentionally carry different display names and local issue
    // ids but the same canonical identity sequence.
    conn.batch_execute(
        "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
         VALUES (500001, 'https://example.invalid/global-cbl', 'rev-1', NOW(), NOW(), NOW());
         INSERT INTO cbl_source_lists
           (id, source_id, source_path, name, declared_issue_count, content_hash,
            revision_sha, active, created_at, updated_at)
         VALUES (500001, 500001, 'lists/shared.xml', 'Shared source', 2, 'hash-1', 'rev-1', true, NOW(), NOW());
         INSERT INTO external_identities
           (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
         VALUES (900001, 'comicvine', 'issue', 'cv-1', 'https://example.invalid/1', '{}'::json, NOW(), NOW()),
                (900002, 'comicvine', 'issue', 'cv-2', 'https://example.invalid/2', '{}'::json, NOW(), NOW()),
                (900003, 'comicvine', 'issue', 'cv-3', 'https://example.invalid/3', '{}'::json, NOW(), NOW());
         INSERT INTO threads
           (id, user_id, title, format, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (500101, 1, 'Owner series', 'single', 3, 11, 'active', '[]'::json, false, false, false, NOW()),
                (500201, 2, 'Reader series', 'single', 2, 22, 'active', '[]'::json, false, false, false, NOW()),
                (500301, 3, 'Third series', 'single', 1, 33, 'active', '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
         VALUES (500101, 500101, '1', 'unread', NULL, NOW(), 1),
                (500102, 500101, '2', 'read', '2026-01-01T00:00:00Z', NOW(), 2),
                (500103, 500101, '3', 'unread', NULL, NOW(), 3),
                (500201, 500201, '1', 'read', '2026-02-02T00:00:00Z', NOW(), 1),
                (500202, 500201, '2', 'unread', NULL, NOW(), 2),
                (500301, 500301, '1', 'unread', NULL, NOW(), 1);
         INSERT INTO issue_external_identity_mappings
           (id, issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         VALUES (500101, 500101, 900001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (500102, 500102, 900002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (500103, 500103, 900003, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (500201, 500201, 900001, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json),
                (500202, 500202, 900002, 'confirmed', 'test', 1.0, NOW(), NOW(), '{}'::json);
         INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at)
         VALUES (500001, 2, 'Reader label', 'source equivalent', 'strict', '2026-01-01T00:00:00Z', NOW()),
                (500002, 1, 'Owner label', 'source equivalent', 'strict', '2026-01-02T00:00:00Z', NOW()),
                (500003, 1, 'Reader label', 'distinct custom list', 'loose', NOW(), NOW()),
                (500004, 3, 'Unresolved', 'identity not mapped', 'loose', NOW(), NOW());
         INSERT INTO custom_cbl_entries
           (id, list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate)
         VALUES (500001, 500001, 500201, 1, NOW(), false, '[]'::json, 'none'),
                (500002, 500001, 500202, 2, NOW(), true, '[]'::json, 'after_previous'),
                (500003, 500002, 500101, 1, NOW(), false, '[]'::json, 'none'),
                (500004, 500002, 500102, 2, NOW(), true, '[]'::json, 'after_previous'),
                (500005, 500003, 500103, 1, NOW(), false, '[]'::json, 'none'),
                (500006, 500004, 500301, 1, NOW(), false, '[]'::json, 'none');
         INSERT INTO custom_cbl_source_links
           (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
            source_content_hash, created_at, updated_at, list_version, selections_json)
         VALUES (500001, 2, 500001, 500001, 'rev-1', 'hash-1', NOW(), NOW(), 1,
                 '{\"picked\":\"user2\"}'::json),
                (500002, 1, 500001, 500002, 'rev-1', 'hash-1', NOW(), NOW(), 1,
                 '{\"picked\":\"user1\"}'::json);"
    )
    .await
    .unwrap();

    // The migration function is created by V12 and is safe to re-run after
    // seeding; refinery also invoked it once on an empty database.
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    let (definitions, entries, adoptions, conflicts) = (
        count(&conn, "global_cbl_lists").await,
        count(&conn, "global_cbl_entries").await,
        count(&conn, "global_cbl_adoptions").await,
        count(&conn, "global_cbl_conflicts").await,
    );
    assert_eq!((definitions, entries, adoptions, conflicts), (3, 4, 4, 1));
    conn.execute("SELECT public.migrate_global_cbl_definitions()", &[])
        .await
        .unwrap();
    assert_eq!(count(&conn, "global_cbl_lists").await, definitions);
    assert_eq!(count(&conn, "global_cbl_entries").await, entries);
    assert_eq!(count(&conn, "global_cbl_adoptions").await, adoptions);
    assert_eq!(count(&conn, "global_cbl_conflicts").await, conflicts);

    let source_key: String = conn
        .query_one(
            "SELECT definition_key FROM global_cbl_lists WHERE source_list_id=500001",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        source_key, "source:500001",
        "source-backed definitions use the durable source identity, not a content hash"
    );
    let source_author: i32 = conn
        .query_one(
            "SELECT author_user_id FROM global_cbl_lists WHERE definition_key=$1",
            &[&source_key],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        source_author, 1,
        "user 1 must win regardless of insertion order"
    );
    let provenance: String = conn
        .query_one(
            "SELECT sl.selections_json->>'picked'
             FROM global_cbl_source_links sl
             JOIN global_cbl_lists g ON g.id=sl.global_list_id
             WHERE g.definition_key=$1",
            &[&source_key],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        provenance, "user1",
        "source provenance must keep the authoritative user-1 selections"
    );
    let row = conn
        .query_one(
            "SELECT
               (SELECT count(*)::bigint FROM global_cbl_lists
                 WHERE definition_key NOT LIKE 'source:%'),
               (SELECT author_user_id FROM global_cbl_lists
                 WHERE name='Reader label' AND source_list_id IS NULL),
               (SELECT e.identity_key FROM global_cbl_entries e
                 JOIN global_cbl_lists g ON g.id=e.global_list_id
                 WHERE g.name='Unresolved')",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        row.get::<_, i64>(0),
        2,
        "distinct same-name lists must not be deduplicated"
    );
    assert_eq!(row.get::<_, i32>(1), 1);
    assert_eq!(
        row.get::<_, String>(2),
        "issue:500301",
        "unmapped issue must be retained"
    );

    let uri = format!("/api/v2/cbl/definitions/{}", source_key.as_str());
    let (status, body) = send(
        &state,
        authed("GET", &uri, &reader_token, &reader_csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["author_user_id"], 1);
    assert_eq!(body["adopted"], true);
    let identities: Vec<&str> = body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["identity_key"].as_str().unwrap())
        .collect();
    assert_eq!(identities, ["ext:900001", "ext:900002"]);

    let (status, report) = send(
        &state,
        authed(
            "GET",
            &format!("{uri}/reconciliation"),
            &owner_token,
            &owner_csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{report:?}");
    assert_eq!(report["sequence_changed"], false);
    assert_eq!(
        report["migration_sequence"], report["global_sequence"],
        "reconciliation must compare against the immutable migration snapshot"
    );
    assert_eq!(report["conflict_count"], 1);

    // A second reader adopts the same definition without cloning it.
    let third_uri = format!("/api/v2/cbl/definitions/{}/adoption", source_key.as_str());
    let (status, body) = send(
        &state,
        authed("POST", &third_uri, &third_token, &third_csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (status, body) = send(
        &state,
        authed("POST", &third_uri, &third_token, &third_csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(count(&conn, "global_cbl_adoptions").await, 5);

    // Adoption never changes personal read state or queue position.
    let state_row = conn
        .query_one(
            "SELECT i.status, i.read_at::text, t.queue_position
             FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id=500201",
            &[],
        )
        .await
        .unwrap();
    let reader_state = (
        state_row.get::<_, String>(0),
        state_row.get::<_, Option<String>>(1),
        state_row.get::<_, i32>(2),
    );
    assert_eq!(reader_state.0, "read");
    assert!(reader_state.1.is_some());
    assert_eq!(reader_state.2, 22);

    // Ordinary readers cannot edit a global definition; the trusted author
    // needs the current revision and shared edits do not touch read state.
    let (status, body) = send(
        &state,
        authed(
            "PATCH",
            &uri,
            &reader_token,
            &reader_csrf,
            Some(json!({"expected_revision": 1, "name": "Hijacked"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body:?}");
    let (status, _) = send(
        &state,
        authed(
            "PATCH",
            &uri,
            &owner_token,
            &owner_csrf,
            Some(json!({"expected_revision": 99, "name": "Stale"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, body) = send(
        &state,
        authed(
            "PATCH",
            &uri,
            &owner_token,
            &owner_csrf,
            Some(json!({"expected_revision": 1, "name": "Renamed globally"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["revision"], 2);
    assert_eq!(body["name"], "Renamed globally");
    assert_eq!(body["entries"].as_array().unwrap().len(), 2);
    let state_row = conn
        .query_one(
            "SELECT i.status, i.read_at::text, t.queue_position
             FROM issues i JOIN threads t ON t.id=i.thread_id WHERE i.id=500201",
            &[],
        )
        .await
        .unwrap();
    let reader_state_after = (
        state_row.get::<_, String>(0),
        state_row.get::<_, Option<String>>(1),
        state_row.get::<_, i32>(2),
    );
    assert_eq!(reader_state_after, reader_state);

    // Shared authored entry edits are set-based, cycle-safe and keep the
    // canonical sequence while leaving personal state alone.
    let (status, body) = send(
        &state,
        authed(
            "PATCH",
            &uri,
            &owner_token,
            &owner_csrf,
            Some(json!({
                "expected_revision": 2,
                "entries": [
                    {"position": 1, "identity_key": "ext:900001", "is_checkpoint": true,
                     "gate": "none"},
                    {"position": 2, "identity_key": "ext:900002", "is_checkpoint": true,
                     "checkpoint_targets": ["ext:900001"], "gate": "after_previous"}
                ]
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["revision"], 3);
    assert_eq!(body["entries"].as_array().unwrap().len(), 2);
    let (status, body) = send(
        &state,
        authed(
            "PATCH",
            &uri,
            &owner_token,
            &owner_csrf,
            Some(json!({
                "expected_revision": 3,
                "entries": [
                    {"position": 1, "identity_key": "ext:900001",
                     "checkpoint_targets": ["ext:900002"], "gate": "none"},
                    {"position": 2, "identity_key": "ext:900002", "gate": "none"}
                ]
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body:?}");
    let revision: i32 = conn
        .query_one(
            "SELECT revision FROM global_cbl_lists WHERE definition_key=$1",
            &[&source_key],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        revision, 3,
        "rejected cyclic edit must not bump the revision"
    );

    // Removing one adoption leaves the definition and the other reader's
    // adoption intact.
    let (status, _) = send(
        &state,
        authed("DELETE", &third_uri, &third_token, &third_csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(count(&conn, "global_cbl_lists").await, 3);
    assert_eq!(count(&conn, "global_cbl_adoptions").await, 4);
    let reader_adopted: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM global_cbl_adoptions
             WHERE user_id=$2 AND global_list_id=(SELECT id FROM global_cbl_lists WHERE definition_key=$1))",
            &[&source_key, &reader_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(reader_adopted);
    let third_adopted: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM global_cbl_adoptions
             WHERE user_id=$2 AND global_list_id=(SELECT id FROM global_cbl_lists WHERE definition_key=$1))",
            &[&source_key, &third_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!third_adopted);

    // Discovery lists one global definition per identity, not one per reader.
    let (status, body) = send(
        &state,
        authed(
            "GET",
            "/api/v2/cbl/definitions",
            &reader_token,
            &reader_csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body.as_array().unwrap().len(), 3);
    let unresolved: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["name"] == "Unresolved")
        .map(|item| item["definition_key"].as_str().unwrap())
        .collect();
    assert_eq!(unresolved.len(), 1, "unresolved identity must be retained");
}

#[tokio::test]
async fn adoption_never_falls_back_to_the_authors_issue_or_personal_state() {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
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
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let participation_id: i32 = conn
        .query_one(
            "SELECT id FROM custom_cbl_lists
             WHERE user_id=$1 AND name='Author private list'",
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
    assert!(
        entries.iter().all(|entry| !entry.1),
        "the author's personal skip must not leak to the adopter"
    );
    assert_eq!(
        entries[0].2,
        json!([]),
        "checkpoint targets must remap to the adopter's own issues"
    );
    let pending: Vec<String> = conn
        .query(
            "SELECT identity_key FROM global_cbl_reader_pending_entries
             WHERE user_id=$1 AND global_list_id=(
                 SELECT id FROM global_cbl_lists WHERE definition_key=$2)
             ORDER BY position",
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
        "an unresolved authored entry stays a durable reader-specific reference"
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
    let visible: Vec<i32> = detail["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["issue_id"].as_i64().unwrap() as i32)
        .collect();
    assert_eq!(visible, vec![700201], "no author issue may be exposed");
}
