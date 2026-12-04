#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup_user(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(
        AppState::new(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("2".into()),
                _ => None,
            })
            .unwrap(),
        )
        .unwrap(),
    );
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header("x-forwarded-for", format!("2001:db8::{:x}", NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"username": username, "email": format!("{username}@example.com"), "password": "correct-horse-battery"}).to_string()))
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
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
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

fn authed(method: &str, uri: &str, token: &str, csrf: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header("x-csrf-token", csrf)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn seed_thread(state: &Arc<AppState>, user_id: i32, title: &str) -> i32 {
    state.pool.get().await.unwrap()
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
             VALUES ($1,$2,0,1,'active','[]'::json,false,false,false,NOW()) RETURNING id",
            &[&user_id, &title],
        ).await.unwrap().get(0)
}

async fn seed_issue(state: &Arc<AppState>, thread_id: i32, number: &str, position: i32) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, position, created_at)
             VALUES ($1,$2,'unread',$3,NOW()) RETURNING id",
            &[&thread_id, &number, &position],
        )
        .await
        .unwrap()
        .get(0)
}

async fn seed_strict_list(
    state: &Arc<AppState>,
    user_id: i32,
    name: &str,
    issue_ids: &[i32],
) -> i32 {
    let list_id: i32 = state.pool.get().await.unwrap()
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, description, created_at, updated_at, mode, overlap_decisions_updated_at)
             VALUES ($1,$2,'',NOW(),NOW(),'strict',NOW()) RETURNING id",
            &[&user_id, &name],
        ).await.unwrap().get(0);
    for (idx, issue_id) in issue_ids.iter().enumerate() {
        state.pool.get().await.unwrap().execute(
            "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
             VALUES ($1,$2,$3,NOW(),false,'[]'::json,'none',false)",
            &[&list_id, &issue_id, &(idx as i32 + 1)],
        ).await.unwrap();
    }
    list_id
}

#[tokio::test]
async fn create_preserves_non_monotonic_order_and_preview_reports_resort_cycle() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654").await;
    let thread_id = seed_thread(&state, user_id, "B.P.R.D.: Hell on Earth").await;

    // Original Julix-saved order: #129, #140-142, #130-139, #143
    let mut ids = vec![];
    for (pos, num) in [
        "129", "140", "141", "142", "130", "131", "132", "133", "134", "135", "136", "137", "138",
        "139", "143",
    ]
    .iter()
    .enumerate()
    {
        ids.push(seed_issue(&state, thread_id, num, pos as i32 + 1).await);
    }
    // Strict list enforces the Julix order, so numeric resort would cycle.
    seed_strict_list(&state, user_id, "B.P.R.D. Hell on Earth Julix", &ids).await;

    // Preview add 101-102
    let preview_resp = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range":"101-102"}),
        ))
        .await
        .unwrap();
    let status = preview_resp.status();
    let bytes = to_bytes(preview_resp.into_body(), 256 * 1024)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body}");

    let default_after: Vec<String> = body["default_outcome"]["after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["issue_number"].as_str().unwrap().to_string())
        .collect();
    let original_order = vec![
        "129", "140", "141", "142", "130", "131", "132", "133", "134", "135", "136", "137", "138",
        "139", "143",
    ];
    // Default preserves relative order of existing issues.
    let existing_in_after: Vec<String> = default_after
        .iter()
        .filter(|n| !["101", "102"].contains(&n.as_str()))
        .cloned()
        .collect();
    assert_eq!(existing_in_after, original_order);
    assert!(body["default_outcome"]["preserves_existing_relative_order"]
        .as_bool()
        .unwrap());

    // Numeric resort should report a cycle.
    let resort = &body["numeric_resort_outcome"];
    assert!(!resort.is_null(), "resort outcome should be present");
    assert!(!resort["can_commit"].as_bool().unwrap());
    let cycles = resort["graph"]["cycles"].as_array().unwrap();
    assert!(
        !cycles.is_empty(),
        "expected cycle in numeric resort preview"
    );

    // Create with default safe behavior
    let create_resp = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range":"101-102"}),
        ))
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);

    // Verify persisted order directly from DB.
    let rows = state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT issue_number FROM issues WHERE thread_id=$1 ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .unwrap();
    let got: Vec<String> = rows.iter().map(|r| r.get(0)).collect();
    let mut expected = original_order
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    expected.push("101".into());
    expected.push("102".into());
    assert_eq!(got, expected);
}

async fn issue_order(state: &Arc<AppState>, thread_id: i32) -> Vec<String> {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT issue_number FROM issues WHERE thread_id=$1 ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect()
}

async fn events_count(state: &Arc<AppState>, thread_id: i32) -> i64 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM events WHERE thread_id=$1 AND type='issues_created'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get::<_, i64>(0)
}

#[tokio::test]
async fn explicit_numeric_resort_commit_reorders_existing_numbers() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-resort").await;
    let thread_id = seed_thread(&state, user_id, "Resort series").await;
    for (pos, num) in ["129", "140", "130"].iter().enumerate() {
        seed_issue(&state, thread_id, num, pos as i32 + 1).await;
    }

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "101"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        body["numeric_resort_outcome"]["can_commit"]
            .as_bool()
            .unwrap(),
        "numeric resort should be committable without a strict-list constraint: {body}"
    );

    let created = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "101", "strategy": "numeric_resort"}),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    assert_eq!(
        issue_order(&state, thread_id).await,
        vec!["101", "129", "130", "140"]
    );
}

#[tokio::test]
async fn preview_cancel_leaves_thread_unchanged() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-cancel").await;
    let thread_id = seed_thread(&state, user_id, "Cancel series").await;
    for (pos, num) in ["129", "140", "130"].iter().enumerate() {
        seed_issue(&state, thread_id, num, pos as i32 + 1).await;
    }
    let before = issue_order(&state, thread_id).await;
    let events_before = events_count(&state, thread_id).await;

    // A preview alone is a cancel: the reader closes without confirming.
    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "101-102"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);

    assert_eq!(issue_order(&state, thread_id).await, before);
    assert_eq!(events_count(&state, thread_id).await, events_before);
}

#[tokio::test]
async fn foreign_reader_cannot_preview_or_create_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-owner").await;
    let thread_id = seed_thread(&state, user_id, "Private series").await;
    seed_issue(&state, thread_id, "1", 1).await;
    let (foreign_token, foreign_csrf, _) = register_user(
        &state,
        &format!("foreign-{}-{}", std::process::id(), unique_suffix()),
    )
    .await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &foreign_token,
            &foreign_csrf,
            json!({"issue_range": "2"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::NOT_FOUND);

    let create = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &foreign_token,
            &foreign_csrf,
            json!({"issue_range": "2"}),
        ))
        .await
        .unwrap();
    assert_eq!(create.status(), StatusCode::NOT_FOUND);
    assert_eq!(issue_order(&state, thread_id).await, vec!["1"]);

    // The owner still sees the unchanged thread.
    let _ = (token, csrf);
}

#[tokio::test]
async fn failed_resort_commit_then_safe_retry_preserves_state() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-retry").await;
    let thread_id = seed_thread(&state, user_id, "Retry series").await;
    let ids = vec![
        seed_issue(&state, thread_id, "129", 1).await,
        seed_issue(&state, thread_id, "140", 2).await,
        seed_issue(&state, thread_id, "130", 3).await,
    ];
    seed_strict_list(&state, user_id, "Authored order", &ids).await;
    let before = issue_order(&state, thread_id).await;
    let events_before = events_count(&state, thread_id).await;

    let failed = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "101", "strategy": "numeric_resort"}),
        ))
        .await
        .unwrap();
    assert!(
        !failed.status().is_success(),
        "resort against a strict authored order must be rejected atomically"
    );
    assert_eq!(issue_order(&state, thread_id).await, before);
    assert_eq!(events_count(&state, thread_id).await, events_before);

    // Retry with the safe default; order survives and the new issue is appended.
    let retried = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "101", "strategy": "safe_default"}),
        ))
        .await
        .unwrap();
    assert_eq!(retried.status(), StatusCode::CREATED);
    assert_eq!(
        issue_order(&state, thread_id).await,
        vec!["129", "140", "130", "101"]
    );
}

async fn seed_session(state: &Arc<AppState>, user_id: i32) -> i32 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO sessions (user_id, started_at, start_die, reading_mode_suggested)
             VALUES ($1, NOW(), 20, false) RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0)
}

async fn seed_series_volume(state: &Arc<AppState>, thread_id: i32, volume_id: &str) {
    let identity_id: i32 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO external_identities
                (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'series', $1, '{}'::json, NOW(), NOW()) RETURNING id",
            &[&volume_id],
        )
        .await
        .unwrap()
        .get(0);
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO thread_external_series_mappings
                (thread_id, external_identity_id, status, created_at, updated_at)
             VALUES ($1, $2, 'confirmed', NOW(), NOW())",
            &[&thread_id, &identity_id],
        )
        .await
        .unwrap();
}

async fn seed_mapped_issue_in_thread(
    state: &Arc<AppState>,
    thread_id: i32,
    user_id: i32,
    number: &str,
    volume_id: &str,
    position: i32,
) -> i32 {
    let pool = state.pool.get().await.unwrap();
    let identity_id: i32 = pool
        .query_one(
            "INSERT INTO external_identities
                (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'issue', $1, json_build_object('volume_id', $2::text), NOW(), NOW())
             RETURNING id",
            &[&format!("4654-{number}-{user_id}-{thread_id}"), &volume_id],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id = seed_issue(state, thread_id, number, position).await;
    pool.execute(
        "INSERT INTO issue_external_identity_mappings
            (issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
         VALUES ($1, $2, 'confirmed', '{}'::json, NOW(), NOW())",
        &[&issue_id, &identity_id],
    )
    .await
    .unwrap();
    issue_id
}

async fn seed_mapped_issue(
    state: &Arc<AppState>,
    user_id: i32,
    number: &str,
    volume_id: &str,
) -> i32 {
    let thread_id = seed_thread(state, user_id, &format!("Mapped series {number}")).await;
    seed_mapped_issue_in_thread(state, thread_id, user_id, number, volume_id, 1).await
}

#[tokio::test]
async fn preview_offers_alias_for_mapped_issue_and_create_requires_acceptance() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-alias").await;
    let thread_id = seed_thread(&state, user_id, "Editing series").await;
    seed_issue(&state, thread_id, "1", 1).await;
    seed_series_volume(&state, thread_id, "1001").await;
    let mapped_issue_id = seed_mapped_issue(&state, user_id, "101", "1001").await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "101-102"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let offers = body["alias_offers"].as_array().expect("alias offers");
    assert_eq!(offers.len(), 1, "{body}");
    assert_eq!(offers[0]["requested_issue_number"], "101");
    assert_eq!(offers[0]["existing_issue_id"], mapped_issue_id);
    assert!(offers[0]["evidence"].as_str().unwrap().contains("identity"));

    let blocked = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "101-102"}),
        ))
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::CONFLICT);
    let bytes = to_bytes(blocked.into_body(), 64 * 1024).await.unwrap();
    let blocked_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        blocked_body["detail"]
            .as_str()
            .unwrap()
            .contains("alias mapping"),
        "{blocked_body}"
    );
    assert_eq!(issue_order(&state, thread_id).await, vec!["1"]);

    let accepted = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({
                "issue_range": "101-102",
                "accepted_alias_numbers": ["101"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::CREATED);
    let bytes = to_bytes(accepted.into_body(), 64 * 1024).await.unwrap();
    let accepted_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(accepted_body["issues"].as_array().unwrap().len(), 1);
    assert_eq!(accepted_body["issues"][0]["issue_number"], "102");
    assert_eq!(issue_order(&state, thread_id).await, vec!["1", "102"]);
}

#[tokio::test]
async fn plain_same_number_issue_is_not_offered_as_an_alias() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-noalias").await;
    let thread_id = seed_thread(&state, user_id, "Editing series").await;
    seed_issue(&state, thread_id, "1", 1).await;
    let other_thread = seed_thread(&state, user_id, "Other series").await;
    seed_issue(&state, other_thread, "101", 1).await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "101"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    // A same-number issue with no identity evidence is only a possible
    // duplicate; it must not block creating a legitimate new issue.
    assert!(
        body["alias_offers"].as_array().unwrap().is_empty(),
        "{body}"
    );

    let created = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "101"}),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    assert_eq!(issue_order(&state, thread_id).await, vec!["1", "101"]);
}

#[tokio::test]
async fn mapped_issue_in_unrelated_series_does_not_block_create() {
    // #6242: adding X-Men Classic #50 must not alias Alpha Flight #50 merely
    // because that number is mapped in another owned series. Without a shared
    // volume identity there is no same-comic offer, so the create is free to
    // proceed instead of returning 409 or silently creating nothing.
    let (state, token, csrf, user_id, _guard) = setup_user("issue-6242-unrelated").await;
    let thread_id = seed_thread(&state, user_id, "X-Men Classic (1990 - 1995)").await;
    seed_issue(&state, thread_id, "1", 1).await;
    seed_series_volume(&state, thread_id, "1001").await;

    let alpha_flight = seed_thread(&state, user_id, "Alpha Flight (1983)").await;
    seed_series_volume(&state, alpha_flight, "2001").await;
    seed_mapped_issue_in_thread(&state, alpha_flight, user_id, "50", "2001", 1).await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "50"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        body["alias_offers"].as_array().unwrap().is_empty(),
        "{body}"
    );

    let created = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "50"}),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let bytes = to_bytes(created.into_body(), 64 * 1024).await.unwrap();
    let created_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(created_body["issues"].as_array().unwrap().len(), 1);
    assert_eq!(created_body["issues"][0]["issue_number"], "50");
    assert_eq!(issue_order(&state, thread_id).await, vec!["1", "50"]);
}

#[tokio::test]
async fn same_comic_alias_is_detected_from_existing_issue_volume_evidence() {
    // A reader may have a mapped issue in the edited series without an
    // explicit thread series mapping; the issue's own volume identity must
    // still establish sameness for a genuine alias offer (#6242).
    let (state, token, csrf, user_id, _guard) = setup_user("issue-6242-same-comic").await;
    let thread_id = seed_thread(&state, user_id, "Daredevil (Vol. 1)").await;
    seed_issue(&state, thread_id, "1", 1).await;
    seed_mapped_issue_in_thread(&state, thread_id, user_id, "233", "3001", 2).await;
    seed_mapped_issue(&state, user_id, "234", "3001").await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "234"}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let offers = body["alias_offers"].as_array().expect("alias offers");
    assert_eq!(offers.len(), 1, "{body}");
    assert_eq!(offers[0]["requested_issue_number"], "234");

    let blocked = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "234"}),
        ))
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::CONFLICT);
    assert_eq!(issue_order(&state, thread_id).await, vec!["1", "233"]);

    let accepted = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({
                "issue_range": "234-235",
                "accepted_alias_numbers": ["234"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::CREATED);
    let bytes = to_bytes(accepted.into_body(), 64 * 1024).await.unwrap();
    let accepted_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(accepted_body["issues"][0]["issue_number"], "235");
    assert_eq!(
        issue_order(&state, thread_id).await,
        vec!["1", "233", "235"]
    );
}

#[tokio::test]
async fn stale_preview_is_rejected_before_any_write_and_fresh_preview_retries() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-stale").await;
    let thread_id = seed_thread(&state, user_id, "Stale series").await;
    let first = seed_issue(&state, thread_id, "1", 1).await;
    let second = seed_issue(&state, thread_id, "2", 2).await;

    let stale = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "3", "expected_issue_ids": [first, second]}),
        ))
        .await
        .unwrap();
    assert_eq!(stale.status(), StatusCode::CREATED);

    // Another writer added an issue after the preview was produced. The same
    // expected IDs must now be refused without touching any row.
    let concurrent = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "4", "expected_issue_ids": [first, second]}),
        ))
        .await
        .unwrap();
    assert_eq!(concurrent.status(), StatusCode::CONFLICT);
    let bytes = to_bytes(concurrent.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        body["detail"].as_str().unwrap().contains("preview"),
        "{body}"
    );
    assert_eq!(issue_order(&state, thread_id).await, vec!["1", "2", "3"]);

    let fresh_id = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT id FROM issues WHERE thread_id=$1 AND issue_number='3'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get::<_, i32>(0);
    let retry = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "4", "expected_issue_ids": [first, second, fresh_id]}),
        ))
        .await
        .unwrap();
    assert_eq!(retry.status(), StatusCode::CREATED);
    assert_eq!(
        issue_order(&state, thread_id).await,
        vec!["1", "2", "3", "4"]
    );
}

#[tokio::test]
async fn committed_create_writes_undo_snapshot_that_restores_ids_order_and_history() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-undo").await;
    let session_id = seed_session(&state, user_id).await;
    let thread_id = seed_thread(&state, user_id, "Undo series").await;
    let first = seed_issue(&state, thread_id, "129", 1).await;
    let second = seed_issue(&state, thread_id, "140", 2).await;
    let third = seed_issue(&state, thread_id, "130", 3).await;
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE issues SET status='read', read_at=NOW() WHERE id=$1",
            &[&second],
        )
        .await
        .unwrap();
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO events (user_id, thread_id, type, issue_id, rating, timestamp)
             VALUES ($1,$2,'rate',$3,4.5,NOW())",
            &[&user_id, &thread_id, &second],
        )
        .await
        .unwrap();
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO dependencies (source_issue_id, target_issue_id, created_at)
             VALUES ($1,$2,NOW())",
            &[&first, &third],
        )
        .await
        .unwrap();

    let created = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "101"}),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let bytes = to_bytes(created.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["undo_session_id"], session_id);
    let snapshot_id = body["undo_snapshot_id"].as_i64().unwrap();

    let snapshot = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT description, snapshot_kind, schema_version FROM snapshots WHERE id=$1",
            &[&(snapshot_id as i32)],
        )
        .await
        .unwrap();
    assert_eq!(snapshot.get::<_, String>(0), "Before Edit Series add");
    assert_eq!(snapshot.get::<_, String>(1), "delta");
    assert_eq!(snapshot.get::<_, i32>(2), 2);

    let restored = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore"),
            &token,
            &csrf,
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(restored.status(), StatusCode::OK);

    let rows = state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, issue_number, status FROM issues WHERE thread_id=$1 ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .unwrap();
    let restored_ids: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
    assert_eq!(restored_ids, vec![first, second, third]);
    assert_eq!(
        rows.iter()
            .map(|row| row.get::<_, String>(1))
            .collect::<Vec<_>>(),
        vec!["129", "140", "130"]
    );
    assert_eq!(
        rows.iter()
            .map(|row| row.get::<_, String>(2))
            .collect::<Vec<_>>(),
        vec!["unread", "read", "unread"]
    );
    let rating_events: i64 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM events WHERE thread_id=$1 AND type='rate'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(rating_events, 1, "undo must not erase rating history");
    let dependencies: i64 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM dependencies WHERE source_issue_id=$1 AND target_issue_id=$2",
            &[&first, &third],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(dependencies, 1, "undo must preserve prerequisite edges");
}

#[tokio::test]
async fn concurrent_sibling_previews_do_not_corrupt_thread_state() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-concurrent").await;
    let thread_id = seed_thread(&state, user_id, "Concurrent series").await;
    for (pos, num) in ["129", "140", "130"].iter().enumerate() {
        seed_issue(&state, thread_id, num, pos as i32 + 1).await;
    }
    let before = issue_order(&state, thread_id).await;

    let (first, second) = tokio::join!(
        async {
            router(state.clone())
                .oneshot(authed(
                    "POST",
                    &format!("/api/v2/threads/{thread_id}/issues/preview"),
                    &token,
                    &csrf,
                    json!({"issue_range": "101"}),
                ))
                .await
                .unwrap()
        },
        async {
            router(state.clone())
                .oneshot(authed(
                    "POST",
                    &format!("/api/v2/threads/{thread_id}/issues/preview"),
                    &token,
                    &csrf,
                    json!({"issue_range": "102"}),
                ))
                .await
                .unwrap()
        },
    );
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(second.status(), StatusCode::OK);
    assert_eq!(issue_order(&state, thread_id).await, before);
}

#[tokio::test]
async fn delete_structure_preview_shows_before_after_and_preserves_state() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-delprev").await;
    let thread_id = seed_thread(&state, user_id, "Authored series").await;
    let first = seed_issue(&state, thread_id, "129", 1).await;
    let removed = seed_issue(&state, thread_id, "140", 2).await;
    let last = seed_issue(&state, thread_id, "130", 3).await;
    seed_strict_list(&state, user_id, "Authored order", &[first, removed, last]).await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/structure-preview"),
            &token,
            &csrf,
            json!({"operation": "delete", "issue_id": removed}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["thread_title"], "Authored series");
    let outcome = &body["default_outcome"];
    assert_eq!(outcome["before"].as_array().unwrap().len(), 3);
    assert_eq!(outcome["after"].as_array().unwrap().len(), 2);
    assert_eq!(outcome["after"][0]["issue_number"], "129");
    assert_eq!(outcome["after"][1]["issue_number"], "130");
    assert_eq!(outcome["after"][1]["position"], 2);
    assert_eq!(
        outcome["before"][1]["effect"].as_str().unwrap(),
        "removed issue #140 from series"
    );
    let labels: Vec<&str> = outcome["before"][0]["source_lists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert!(labels.contains(&"Authored order"), "{body}");
    assert_eq!(outcome["graph"]["status"], "ok");
    assert_eq!(outcome["can_commit"], true);
    assert_eq!(body["expected_issue_ids"].as_array().unwrap().len(), 3);

    // Preview is read-only: no issue was actually deleted.
    assert_eq!(
        issue_order(&state, thread_id).await,
        vec!["129", "140", "130"]
    );
}

#[tokio::test]
async fn reorder_structure_preview_shows_projected_order_and_rejects_invalid_sets() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-reordprev").await;
    let thread_id = seed_thread(&state, user_id, "Authored series").await;
    let first = seed_issue(&state, thread_id, "129", 1).await;
    let second = seed_issue(&state, thread_id, "130", 2).await;
    let third = seed_issue(&state, thread_id, "131", 3).await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/structure-preview"),
            &token,
            &csrf,
            json!({"operation": "reorder", "issue_ids": [third, first, second]}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let outcome = &body["default_outcome"];
    let before: Vec<&str> = outcome["before"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["issue_number"].as_str().unwrap())
        .collect();
    let after: Vec<&str> = outcome["after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["issue_number"].as_str().unwrap())
        .collect();
    assert_eq!(before, vec!["129", "130", "131"]);
    assert_eq!(after, vec!["131", "129", "130"]);
    assert_eq!(outcome["after"][0]["position"], 1);
    assert_eq!(outcome["preserves_existing_relative_order"], false);
    assert_eq!(outcome["graph"]["status"], "ok");
    assert_eq!(
        issue_order(&state, thread_id).await,
        vec!["129", "130", "131"]
    );

    // A partial or unknown id set is a concrete 400 explanation, not a 500.
    let partial = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/structure-preview"),
            &token,
            &csrf,
            json!({"operation": "reorder", "issue_ids": [first, second]}),
        ))
        .await
        .unwrap();
    assert_eq!(partial.status(), StatusCode::BAD_REQUEST);
    let unknown = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/structure-preview"),
            &token,
            &csrf,
            json!({"operation": "delete", "issue_id": 999999}),
        ))
        .await
        .unwrap();
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        issue_order(&state, thread_id).await,
        vec!["129", "130", "131"]
    );
}

/// #5863: the Edit Series Add box accepts Annual/Special/fractional labels.
/// The preview must succeed for them and the committed series must keep every
/// added label as its own issue with a distinct id, number and position.
#[tokio::test]
async fn annual_special_and_fractional_issues_preview_then_commit_as_distinct_rows() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-5863-annual").await;
    let thread_id = seed_thread(&state, user_id, "QA Annuals 20261031").await;
    let first = seed_issue(&state, thread_id, "1", 1).await;
    let second = seed_issue(&state, thread_id, "2", 2).await;
    let before = issue_order(&state, thread_id).await;
    let events_before = events_count(&state, thread_id).await;

    let requested = ["Annual 1", "Special 1", "0.5", "0", "Annual 3"];
    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": requested.join(", ")}),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let outcome = &body["default_outcome"];
    assert_eq!(outcome["can_commit"], true, "{body}");

    let added: Vec<&str> = outcome["added_issue_numbers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    assert_eq!(added.len(), requested.len(), "{body}");
    for number in requested {
        assert!(added.contains(&number), "{number} missing from {body}");
    }
    let after = outcome["after"].as_array().unwrap();
    for number in requested {
        assert_eq!(
            after
                .iter()
                .filter(|item| item["issue_number"].as_str() == Some(number))
                .count(),
            1,
            "{number} must appear exactly once in the preview: {body}"
        );
    }
    let new_rows: Vec<&Value> = after.iter().filter(|item| item["is_new"] == true).collect();
    assert_eq!(new_rows.len(), requested.len());
    for item in new_rows {
        assert!(
            item["issue_id"].is_null(),
            "a previewed new issue has no persisted id yet: {item}"
        );
    }
    // A preview never writes: cancel leaves the thread and history untouched.
    assert_eq!(issue_order(&state, thread_id).await, before);
    assert_eq!(events_count(&state, thread_id).await, events_before);

    let expected_issue_ids: Vec<i32> = body["expected_issue_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(expected_issue_ids, vec![first, second]);

    let created = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({
                "issue_range": requested.join(", "),
                "strategy": "safe_default",
                "expected_issue_ids": expected_issue_ids,
            }),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);

    let rows = state
        .pool
        .get()
        .await
        .unwrap()
        .query(
            "SELECT id, issue_number, position FROM issues
             WHERE thread_id=$1 ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .unwrap();
    let committed: Vec<(i32, String, i32)> = rows
        .iter()
        .map(|row| (row.get(0), row.get::<_, String>(1), row.get(2)))
        .collect();
    assert_eq!(committed.len(), requested.len() + 2);
    let mut ids = std::collections::BTreeSet::new();
    let mut positions = std::collections::BTreeSet::new();
    let mut numbers = std::collections::BTreeSet::new();
    for (id, number, position) in &committed {
        assert!(ids.insert(*id), "duplicate identity for #{number}");
        assert!(
            positions.insert(*position),
            "duplicate position for #{number}"
        );
        assert!(numbers.insert(number.clone()), "duplicate number #{number}");
    }
    for number in requested {
        assert!(numbers.contains(number), "{number} was not committed");
    }
    // What was previewed is exactly what was committed, including order.
    let committed_order: Vec<&str> = committed.iter().map(|(_, n, _)| n.as_str()).collect();
    let previewed_order: Vec<&str> = after
        .iter()
        .map(|item| item["issue_number"].as_str().unwrap())
        .collect();
    assert_eq!(committed_order, previewed_order);
    assert!(
        committed_order.iter().position(|n| *n == "1").unwrap()
            < committed_order.iter().position(|n| *n == "2").unwrap(),
        "existing relative order must be preserved"
    );
}
