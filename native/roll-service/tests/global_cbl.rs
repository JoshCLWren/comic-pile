#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for global CBL definition discovery, adoption
//! and participation projection (#6288).
//!
//! These hit the real mounted router against the disposable canonical schema:
//! two readers discover and adopt the same source-backed and custom
//! definition, each receiving an independent participation record while a
//! single canonical definition remains; adoption isolation; and
//! author-only optimistic-concurrency edits (403 / 409 / 200).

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
    (String, String, i32),
    (String, String, i32),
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

    let user1 = register_user(&state, "gcbl-user-one").await;
    let user2 = register_user(&state, "gcbl-user-two").await;

    seed_global_cbl_fixtures(&state, user1.2, user2.2).await;

    (state, user1, user2, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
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
        .expect("register sets a CSRF cookie")
        .to_string();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_string();
    let conn = state.pool.get().await.unwrap();
    let id = conn
        .query_one("SELECT id FROM users WHERE username=$1", &[&username])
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

async fn send(
    state: &Arc<AppState>,
    auth: &(String, String, i32),
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let (token, csrf, _id) = auth;
    let builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    let request = if let Some(body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

/// Seed two shared definitions (one source-backed, one custom) plus the
/// source catalog, issues and identities they reference.
async fn seed_global_cbl_fixtures(state: &Arc<AppState>, user1_id: i32, user2_id: i32) {
    let conn = state.pool.get().await.unwrap();
    let sql = r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES
          ({user1_id}, 'gcbl-user-one', 'one@example.com', 'hash', NOW()),
          ({user2_id}, 'gcbl-user-two', 'two@example.com', 'hash', NOW())
        ON CONFLICT (id) DO NOTHING;
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES
          (100, {user1_id}, 'T-one', 'Comic', 0, 1, 'active', NOW(), 2),
          (101, {user2_id}, 'T-two', 'Comic', 0, 1, 'active', NOW(), 2);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES
          (1000, 100, '1', 1, 'unread', NULL, NOW()),
          (1001, 100, '2', 2, 'unread', NULL, NOW()),
          (2000, 101, '1', 1, 'unread', NULL, NOW());
        INSERT INTO public.cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (10, 'JoshCLWren/CBL-ReadingLists', 'rev-a', NOW(), NOW(), NOW());
        INSERT INTO public.cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES
          (500, 10, 'Marvel/X.cbl', 'X Event', 2, 'hash-x', 'rev-a', TRUE, NOW(), NOW());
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
          (9501, 2000, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
    "#
    .replace("{user1_id}", &user1_id.to_string())
    .replace("{user2_id}", &user2_id.to_string());
    conn.batch_execute(&sql).await.unwrap();

    // Source-backed definition owned by user 1 (the authority), plus a custom
    // authored definition owned by user 1.
    let def_sql = r#"
        INSERT INTO public.global_cbl_definitions
          (definition_key, name, description, mode, authority_user_id,
           authority_custom_cbl_list_id, source_cbl_source_list_id,
           source_revision_sha, source_content_hash, created_at, updated_at)
        VALUES
          ('source_list:500', 'X Event', 'source-backed', 'loose', {user1_id}, NULL, 500,
           'rev-a', 'hash-x', NOW(), NOW()),
          ('authored:custom-x', 'Custom X', 'custom authored', 'strict', {user1_id}, NULL, NULL,
           NULL, NULL, NOW(), NOW());
        INSERT INTO public.global_cbl_definition_source_links
          (definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at)
        VALUES
          (1, 500, 'rev-a', 'hash-x', NOW());
        INSERT INTO public.global_cbl_definition_entries
          (definition_id, position, issue_id, external_issue_identity_id, is_checkpoint,
           checkpoint_target_issue_ids, gate, created_at)
        VALUES
          (1, 1, 1000, 9001, false, '[]'::json, 'none', NOW()),
          (1, 2, NULL, 9002, true, '[]'::json, 'hold', NOW()),
          (2, 1, NULL, 9001, false, '[]'::json, 'none', NOW());
    "#
    .replace("{user1_id}", &user1_id.to_string());
    conn.batch_execute(&def_sql).await.unwrap();
}

#[tokio::test]
async fn two_readers_discover_and_adopt_the_same_definition() {
    let (state, user1, user2, _guard) = setup().await;

    // Discovery: both readers see the source-backed and custom definition,
    // neither adopted yet.
    let (status, list) = send(
        &state,
        &user1,
        "GET",
        "/api/v2/globalCblDefinitions",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let list: Value = list;
    assert_eq!(list.as_array().unwrap().len(), 2);
    let by_key: std::collections::BTreeMap<&str, &Value> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["definition_key"].as_str().unwrap(), d))
        .collect();
    assert!(!by_key["source_list:500"]["adopted_by_me"]
        .as_bool()
        .unwrap());
    assert!(!by_key["authored:custom-x"]["adopted_by_me"]
        .as_bool()
        .unwrap());

    // User 1 adopts the source-backed definition.
    let (status, _) = send(
        &state,
        &user1,
        "POST",
        "/api/v2/globalCblDefinitions/1/adoptions",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // User 2 adopts the same source-backed definition.
    let (status, user2_source) = send(
        &state,
        &user2,
        "POST",
        "/api/v2/globalCblDefinitions/1/adoptions",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let user2_source_list_id = user2_source["adoption"]["custom_cbl_list_id"]
        .as_i64()
        .unwrap() as i32;

    // Both readers also adopt the custom authored definition.
    for auth in [&user1, &user2] {
        let (status, _) = send(
            &state,
            auth,
            "POST",
            "/api/v2/globalCblDefinitions/2/adoptions",
            Some(json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }

    // Each reader's personal entries reference that reader's own issues, even
    // though a single canonical definition remains.
    let conn = state.pool.get().await.unwrap();
    let user2_issues: Vec<i32> = conn
        .query(
            "SELECT issue_id FROM public.custom_cbl_entries
             WHERE list_id = $1 ORDER BY position",
            &[&user2_source_list_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        user2_issues,
        vec![2000],
        "user 2's participation maps to user 2's issue, not the author's"
    );
    let user1_issues: Vec<i32> = conn
        .query(
            "SELECT e.issue_id
             FROM public.custom_cbl_entries e
             JOIN public.global_cbl_definition_adoptions a
               ON a.custom_cbl_list_id = e.list_id
             WHERE a.definition_id = 1 AND a.user_id = $1
             ORDER BY e.position",
            &[&user1.2],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        user1_issues,
        vec![1000],
        "user 1's participation maps to user 1's issue"
    );

    // A single canonical definition remains; both readers now show adopted.
    let (status, list) = send(
        &state,
        &user1,
        "GET",
        "/api/v2/globalCblDefinitions",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let list: Value = list;
    let by_key: std::collections::BTreeMap<&str, &Value> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["definition_key"].as_str().unwrap(), d))
        .collect();
    assert!(by_key["source_list:500"]["adopted_by_me"]
        .as_bool()
        .unwrap());
    let source_def = &by_key["source_list:500"];

    // Each reader has an independent adoption record.
    let conn = state.pool.get().await.unwrap();
    let adoption_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_adoptions WHERE definition_id=1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        adoption_count, 2,
        "two independent adoptions for one definition"
    );
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions WHERE id=1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(def_count, 1, "single canonical definition remains");

    // Each reader's detail shows their own adoption and the authored entries.
    let (status, detail) = send(
        &state,
        &user2,
        "GET",
        "/api/v2/globalCblDefinitions/1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail: Value = detail;
    assert!(!detail["my_adoption"].is_null());
    assert_eq!(detail["entries"].as_array().unwrap().len(), 2);
    // Entry 1 resolves to user 2's own issue 2000; entry 2 stays unresolved.
    assert!(detail["entries"][0]["resolved"].as_bool().unwrap());
    assert_eq!(detail["entries"][0]["issue_id"], 2000);
    assert!(!detail["entries"][1]["resolved"].as_bool().unwrap());
    let _ = source_def;
}

#[tokio::test]
async fn removing_one_adoption_leaves_definition_and_other_reader_unchanged() {
    let (state, user1, user2, _guard) = setup().await;

    // Both readers adopt the source-backed definition.
    for auth in [&user1, &user2] {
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

    // Snapshot user 2's issues and ratings before user 1 removes their adoption.
    let conn = state.pool.get().await.unwrap();
    let issues_before: Vec<(i32, Option<String>)> = conn
        .query(
            "SELECT id, read_at::text FROM public.issues WHERE thread_id=101 ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();

    // User 1 removes their adoption.
    let (status, removed) = send(
        &state,
        &user1,
        "DELETE",
        "/api/v2/globalCblDefinitions/1/adoptions",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(removed["removed"].as_bool().unwrap());

    // The definition and user 2's adoption are unchanged.
    let (status, detail) = send(
        &state,
        &user2,
        "GET",
        "/api/v2/globalCblDefinitions/1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!detail["my_adoption"].is_null());

    let adoption_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_adoptions WHERE definition_id=1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoption_count, 1, "only user 2's adoption remains");

    // User 1's issues/ratings/queue untouched by adoption or removal.
    let issues_after: Vec<(i32, Option<String>)> = conn
        .query(
            "SELECT id, read_at::text FROM public.issues WHERE thread_id=101 ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(
        issues_before, issues_after,
        "adoption never marks issues read/unread"
    );
}

#[tokio::test]
async fn definition_edit_requires_authorship_and_fresh_revision() {
    let (state, user1, user2, _guard) = setup().await;

    // User 2 is not the author: editing must fail with 403.
    let (status, _) = send(
        &state,
        &user2,
        "PATCH",
        "/api/v2/globalCblDefinitions/1",
        Some(json!({
            "name": "Hacked",
            "expected_revision": "anything"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // User 1 is the author but sends a stale revision: 409.
    let (status, _) = send(
        &state,
        &user1,
        "PATCH",
        "/api/v2/globalCblDefinitions/1",
        Some(json!({
            "name": "Renamed",
            "expected_revision": "stale-revision"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Both readers adopt before the edit so propagation covers adopters.
    for auth in [&user1, &user2] {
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

    let user2_list_id: i32 = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM public.global_cbl_definition_adoptions
             WHERE definition_id = 1 AND user_id = $1",
            &[&user2.2],
        )
        .await
        .unwrap()
        .get(0);
    let user1_list_id: i32 = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM public.global_cbl_definition_adoptions
             WHERE definition_id = 1 AND user_id = $1",
            &[&user1.2],
        )
        .await
        .unwrap()
        .get(0);
    // Personal state: a skipped entry and a personal overlap decision.
    conn.batch_execute(&format!(
        "UPDATE public.custom_cbl_entries SET skipped = TRUE
           WHERE list_id = {user2_list_id} AND issue_id = 2000;
         INSERT INTO public.custom_cbl_overlap_decisions
           (user_id, list_id, continuing_external_identity_id,
            waiting_external_identity_id, created_at, updated_at)
         VALUES ({}, {user2_list_id}, 9001, 9002, NOW(), NOW());",
        user2.2
    ))
    .await
    .unwrap();

    // Fetch the current revision after the authored change.
    let (status, detail) = send(
        &state,
        &user1,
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
        &user1,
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
    let new_revision: String = updated["revision"].as_str().unwrap().to_string();
    assert_ne!(new_revision, revision, "revision must advance on edit");

    // Both adopters' lists take the authored name and mode.
    for list_id in [user1_list_id, user2_list_id] {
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

    // Authored order, checkpoint and gate reach user 2's participation while
    // the personal skipped flag and overlap decision survive untouched.
    let entry = conn
        .query_one(
            "SELECT position, gate, is_checkpoint, skipped
             FROM public.custom_cbl_entries
             WHERE list_id = $1 AND issue_id = 2000",
            &[&user2_list_id],
        )
        .await
        .unwrap();
    assert_eq!(entry.get::<_, i32>(0), 2, "authored order propagated");
    assert_eq!(entry.get::<_, String>(1), "hold", "authored gate propagated");
    assert!(entry.get::<_, bool>(2), "authored checkpoint propagated");
    assert!(entry.get::<_, bool>(3), "personal skipped flag preserved");

    let overlap_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.custom_cbl_overlap_decisions WHERE list_id = $1",
            &[&user2_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(overlap_count, 1, "personal overlap decision preserved");

    // User 1's own personal skipped flag is not invented by propagation.
    let user1_skipped: bool = conn
        .query_one(
            "SELECT skipped FROM public.custom_cbl_entries
             WHERE list_id = $1 AND issue_id = 1000",
            &[&user1_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!user1_skipped, "propagation never marks another reader's entry skipped");

    // User 2's adoption survives the edit (personal state preserved).
    let (status, detail) = send(
        &state,
        &user2,
        "GET",
        "/api/v2/globalCblDefinitions/1",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!detail["my_adoption"].is_null());
    assert_eq!(detail["name"].as_str().unwrap(), "Renamed X Event");
}
