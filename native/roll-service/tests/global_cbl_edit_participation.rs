#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6290: Reading List create/update through the shared global CBL definition
//! layer.
//!
//! DB-backed HTTP tests proving that create and update on the v2 Reading List
//! surface write one shared definition plus the caller's participation, that
//! the authority's edit advances the definition revision, and that a reader
//! cannot overwrite another reader's definition.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_IP: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(700);

pub const PASSWORD: &str = "correct-horse-battery";

#[derive(Clone)]
struct Reader {
    id: i32,
    token: String,
    csrf: String,
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies: Vec<String> = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| {
            value
                .to_str()
                .ok()
                .map(|s| s.split(';').next().unwrap().to_owned())
        })
        .collect();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body, cookies)
}

fn extract_csrf(cookies: &[String]) -> String {
    cookies
        .iter()
        .find_map(|cookie| {
            cookie
                .strip_prefix("csrf_token=")
                .map(|rest| rest.split(';').next().unwrap().to_owned())
        })
        .expect("csrf cookie in register response")
}

async fn register(state: &Arc<AppState>, label: &str) -> Reader {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let ip = NEXT_IP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (status, body, cookies) = send(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", format!("198.51.102.{ip}"))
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
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let csrf = extract_csrf(&cookies);
    let conn = state.pool.get().await.unwrap();
    let id: i32 = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    Reader {
        id,
        token: body["access_token"].as_str().unwrap().to_owned(),
        csrf,
    }
}

async fn authed(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    reader: &Reader,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let (status, value, _) = send(
        state,
        builder
            .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
            .unwrap(),
    )
    .await;
    (status, value)
}

async fn setup() -> (Arc<AppState>, Reader, tokio::sync::MutexGuard<'static, ()>) {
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
    let reader = register(&state, "rcbl-reader").await;
    (state, reader, guard)
}

async fn seed_issues(state: &Arc<AppState>, user_id: i32) -> Vec<i32> {
    let conn = state.pool.get().await.unwrap();
    let thread_id = 82000 + user_id;
    conn.execute(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES ($1, $2, 'Test Series', 3, 1, 'active', '[]'::json, false, false, false, NOW())",
        &[&thread_id, &user_id],
    )
    .await
    .unwrap();
    let mut ids = Vec::new();
    for n in 1..=3 {
        let issue_id = 83000 + user_id * 10 + n;
        conn.execute(
            "INSERT INTO issues (id, thread_id, issue_number, position, status, read_at, created_at)
             VALUES ($1, $2, $3, $4, 'unread', NULL, NOW())",
            &[&issue_id, &thread_id, &format!("{n}"), &n],
        )
        .await
        .unwrap();
        ids.push(issue_id);
    }
    drop(conn);
    ids
}

#[tokio::test]
async fn create_reading_list_writes_one_shared_definition_and_adoption() {
    let (state, reader, _guard) = setup().await;
    let issue_ids = seed_issues(&state, reader.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &reader,
        Some(json!({
            "name": "Shared Definition List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE authority_user_id = $1",
            &[&reader.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(def_count, 1, "one shared definition per manual create");

    let adoption_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE user_id = $1 AND custom_cbl_list_id = $2",
            &[&reader.id, &list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoption_count, 1, "caller adopts the shared definition");

    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = (SELECT id FROM global_cbl_definitions WHERE authority_user_id = $1)",
            &[&reader.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        entry_count,
        issue_ids.len() as i64,
        "definition entries mirror the list"
    );
}

#[tokio::test]
async fn update_reading_list_edits_shared_definition_and_propagates() {
    let (state, reader, _guard) = setup().await;
    let issue_ids = seed_issues(&state, reader.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &reader,
        Some(json!({
            "name": "Editable List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let updated_at = body["updated_at"].as_str().unwrap().to_owned();
    let conn = state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &reader.id],
        )
        .await
        .unwrap()
        .get(0);
    let revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);

    let (status, body) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &reader,
        Some(json!({
            "expected_updated_at": updated_at,
            "name": "Renamed List",
            "issue_ids": vec![issue_ids[0]],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "Renamed List", "{body}");

    let conn = state.pool.get().await.unwrap();
    let new_revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_ne!(
        new_revision, revision,
        "edit must advance the definition revision"
    );
    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entry_count, 1, "definition now has one entry");
}

#[tokio::test]
async fn non_authority_cannot_overwrite_another_readers_definition() {
    let (state, authority, _guard) = setup().await;
    let issue_ids = seed_issues(&state, authority.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Authority List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let updated_at = body["updated_at"].as_str().unwrap().to_owned();

    let outsider = register(&state, "rcbl-outsider").await;

    let (status, body) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &outsider,
        Some(json!({
            "expected_updated_at": updated_at,
            "name": "Hijacked",
            "issue_ids": issue_ids.clone(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, _) = authed(
        &state,
        "DELETE",
        &format!("/api/v2/reading-lists/{list_id}"),
        &outsider,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let conn = state.pool.get().await.unwrap();
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE authority_user_id = $1",
            &[&authority.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        def_count, 1,
        "outsider could not remove the authority's definition"
    );
}

#[tokio::test]
async fn concurrent_update_same_definition_one_wins_one_conflicts() {
    let (state, authority, _guard) = setup().await;
    let issue_ids = seed_issues(&state, authority.id).await;

    // Create initial list
    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Concurrent Edit List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let list_updated_at = body["updated_at"].as_str().unwrap().to_owned();

    // Fetch the definition revision
    let conn = state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &authority.id],
        )
        .await
        .unwrap()
        .get(0);
    let revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);

    // Two concurrent updates with the same expected list updated_at
    // The first to commit will update the list's updated_at during propagation,
    // causing the second to fail with a stale write error (list-level) or
    // definition revision conflict (definition-level). Both are valid conflicts.
    let state1 = state.clone();
    let state2 = state.clone();
    let auth1 = authority.clone();
    let auth2 = authority.clone();
    let lid1 = list_id;
    let lid2 = list_id;
    let issue_ids_1 = issue_ids.clone();
    let issue_ids_2 = issue_ids.clone();
    let expected_updated_at_1 = list_updated_at.clone();
    let expected_updated_at_2 = list_updated_at.clone();

    let task1 = tokio::spawn(async move {
        authed(
            &state1,
            "PUT",
            &format!("/api/v2/reading-lists/{lid1}"),
            &auth1,
            Some(json!({
                "expected_updated_at": expected_updated_at_1,
                "name": "Updated by Task 1",
                "issue_ids": vec![issue_ids_1[0]],
            })),
        )
        .await
    });

    let task2 = tokio::spawn(async move {
        authed(
            &state2,
            "PUT",
            &format!("/api/v2/reading-lists/{lid2}"),
            &auth2,
            Some(json!({
                "expected_updated_at": expected_updated_at_2,
                "name": "Updated by Task 2",
                "issue_ids": vec![issue_ids_2[1]],
            })),
        )
        .await
    });

    let (res1, res2) = tokio::join!(task1, task2);
    let (status1, body1) = res1.unwrap();
    let (status2, body2) = res2.unwrap();

    // Exactly one should succeed (200), the other should get a conflict error (409)
    // The conflict can be either "reading_list_stale_write" (list-level) or
    // "global_cbl_definition_revision_conflict" (definition-level).
    let success_count = [status1, status2].iter().filter(|s| **s == StatusCode::OK).count();
    let conflict_count = [status1, status2].iter().filter(|s| **s == StatusCode::CONFLICT).count();
    assert_eq!(success_count, 1, "exactly one update succeeds, got: {body1} / {body2}");
    assert_eq!(conflict_count, 1, "exactly one update gets a conflict error");

    // Verify the definition was only updated once (by the winner)
    let conn = state.pool.get().await.unwrap();
    let final_revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_ne!(final_revision, revision, "definition revision must have advanced");

    // Verify no partial propagation: the winner's entries should be the only ones
    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entry_count, 1, "definition has exactly one entry from the winner");
    drop(conn);
}

#[tokio::test]
async fn concurrent_adoption_same_source_one_wins() {
    let (state, authority, _guard) = setup().await;
    let issue_ids = seed_issues(&state, authority.id).await;

    // Create a source CBL list first
    let conn = state.pool.get().await.unwrap();
    let source_list_id: i32 = conn
        .query_one(
            "INSERT INTO cbl_source_lists (source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at) VALUES (999, '/test/source', 'Source for Concurrent Adopt', 3, 'hash', 'rev', true, NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    // Add issues to the source list
    for (pos, issue_id) in issue_ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO cbl_source_list_entries (cbl_source_list_id, issue_id, position, created_at) VALUES ($1, $2, $3, NOW())",
            &[&source_list_id, issue_id, &(pos as i32)],
        )
        .await
        .unwrap();
    }
    let revision_sha = "test-rev-concurrent-adopt";
    let content_hash = "test-hash-concurrent-adopt";
    conn.execute(
        "UPDATE cbl_source_lists SET revision_sha = $1, content_hash = $2, updated_at = NOW() WHERE id = $3",
        &[&revision_sha, &content_hash, &source_list_id],
    )
    .await
    .unwrap();
    drop(conn);

    // Two readers concurrently adopt the same source
    let reader1 = register(&state, "rcbl-adopter1").await;
    let reader2 = register(&state, "rcbl-adopter2").await;

    let state1 = state.clone();
    let state2 = state.clone();
    let r1 = reader1.clone();
    let r2 = reader2.clone();
    let sl1 = source_list_id;
    let sl2 = source_list_id;
    let _rev1 = revision_sha.to_string();
    let _rev2 = revision_sha.to_string();
    let hash1 = content_hash.to_string();
    let hash2 = content_hash.to_string();
    let issue_ids_1 = issue_ids.clone();
    let issue_ids_2 = issue_ids.clone();

    let task1 = tokio::spawn(async move {
        authed(
            &state1,
            "POST",
            "/api/v2/reading-lists",
            &r1,
            Some(json!({
                "name": "Adopted List 1",
                "source_list_id": sl1,
                "revision_sha": revision_sha,
                "content_hash": hash1,
                "issue_ids": issue_ids_1,
            })),
        )
        .await
    });

    let task2 = tokio::spawn(async move {
        authed(
            &state2,
            "POST",
            "/api/v2/reading-lists",
            &r2,
            Some(json!({
                "name": "Adopted List 2",
                "source_list_id": sl2,
                "revision_sha": revision_sha,
                "content_hash": hash2,
                "issue_ids": issue_ids_2,
            })),
        )
        .await
    });

    let (res1, res2) = tokio::join!(task1, task2);
    let (status1, body1) = res1.unwrap();
    let (status2, body2) = res2.unwrap();

    // Both should succeed in creating their participation lists (201)
    // But they should share the SAME definition
    assert_eq!(status1, StatusCode::CREATED, "adopter 1: {body1}");
    assert_eq!(status2, StatusCode::CREATED, "adopter 2: {body2}");

    let _list1_id = body1["id"].as_i64().unwrap() as i32;
    let _list2_id = body2["id"].as_i64().unwrap() as i32;

    // Verify they share one definition
    let conn = state.pool.get().await.unwrap();
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE source_cbl_source_list_id = $1",
            &[&source_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(def_count, 1, "only one shared definition for the source");

    let adoption_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE definition_id = (SELECT id FROM global_cbl_definitions WHERE source_cbl_source_list_id = $1)",
            &[&source_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoption_count, 2, "both readers adopted the same definition");
    drop(conn);
}

#[tokio::test]
async fn concurrent_delete_and_edit_no_partial_propagation() {
    let (state, authority, _guard) = setup().await;
    let issue_ids = seed_issues(&state, authority.id).await;

    // Create initial list
    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Delete vs Edit List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let updated_at = body["updated_at"].as_str().unwrap().to_owned();

    // Fetch the definition revision
    let conn = state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &authority.id],
        )
        .await
        .unwrap()
        .get(0);
    let revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);

    // Concurrent: one task deletes the list, another tries to edit it
    let state1 = state.clone();
    let state2 = state.clone();
    let auth1 = authority.clone();
    let auth2 = authority.clone();
    let lid1 = list_id;
    let lid2 = list_id;
    let _rev1 = revision.clone();
    let rev2 = updated_at.clone(); // delete uses list's updated_at, edit uses definition revision
    let issue_ids_edit = issue_ids.clone();

    let task_delete = tokio::spawn(async move {
        authed(
            &state1,
            "DELETE",
            &format!("/api/v2/reading-lists/{lid1}"),
            &auth1,
            None,
        )
        .await
    });

    let task_edit = tokio::spawn(async move {
        authed(
            &state2,
            "PUT",
            &format!("/api/v2/reading-lists/{lid2}"),
            &auth2,
            Some(json!({
                "expected_updated_at": rev2, // Note: this is the list's updated_at, not definition revision
                "name": "Edited during delete",
                "issue_ids": vec![issue_ids_edit[0]],
            })),
        )
        .await
    });

    let (res_delete, res_edit) = tokio::join!(task_delete, task_edit);
    let (status_delete, _body_delete) = res_delete.unwrap();
    let (status_edit, _body_edit) = res_edit.unwrap();

    // One should succeed, the other should get 404 (list not found)
    // The exact outcome depends on timing, but neither should leave partial state
    let success_count = [status_delete, status_edit].iter().filter(|s| **s == StatusCode::OK || **s == StatusCode::NO_CONTENT).count();
    let not_found_count = [status_delete, status_edit].iter().filter(|s| **s == StatusCode::NOT_FOUND).count();
    assert!(success_count >= 1, "at least one operation succeeds");
    assert!(not_found_count >= 1, "at least one operation gets 404");

    // Verify definition state is consistent: either deleted (if no other adoptions) or intact
    let conn = state.pool.get().await.unwrap();
    let def_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM global_cbl_definitions WHERE id = $1)",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    let adoption_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM global_cbl_definition_adoptions WHERE definition_id = $1 AND custom_cbl_list_id = $2)",
            &[&definition_id, &list_id],
        )
        .await
        .unwrap()
        .get(0);
    // If adoption exists, definition should exist. If adoption gone, definition may be gone (if authority).
    if adoption_exists {
        assert!(def_exists, "definition must exist if adoption exists");
    }
    drop(conn);
}
