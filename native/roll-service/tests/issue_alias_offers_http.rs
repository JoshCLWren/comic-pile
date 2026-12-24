#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Regression coverage for #6242: Edit Series add-issues alias offers must be
//! limited to the same comic (same provider volume), so an unrelated series
//! with the same issue number cannot block or silently swallow the create.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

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
                // Fixture-only budget (cf. #7068): register runs a debug-build
                // bcrypt hash inside the request budget, which can exceed the
                // production timeouts under CI parallel load.
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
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
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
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

async fn seed_mapped_issue(
    state: &Arc<AppState>,
    thread_id: i32,
    number: &str,
    volume_id: &str,
    position: i32,
) -> i32 {
    let issue_id = seed_issue(state, thread_id, number, position).await;
    let pool = state.pool.get().await.unwrap();
    let identity_id: i32 = pool
        .query_one(
            "INSERT INTO external_identities
            (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES ('comicvine', 'issue', $1, json_build_object('volume_id', $2::text), NOW(), NOW())
         RETURNING id",
            &[
                &format!("4000-{}", 1_000_000_000_000_i64 + i64::from(issue_id)),
                &volume_id,
            ],
        )
        .await
        .unwrap()
        .get(0);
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

#[tokio::test]
async fn accepted_alias_only_preview_and_create_are_source_preserving_noops() {
    // #6587: after the reader accepts an alias, re-previewing and saving the
    // same range must not fail with "All issues in range already exist". The
    // accepted alias reuses the source issue and creates no hidden row.
    let (state, token, csrf, user_id, _guard) = setup_user("issue-6587-alias-noop").await;
    let thread_id = seed_thread(&state, user_id, "Editing series").await;
    seed_issue(&state, thread_id, "1", 1).await;
    seed_series_volume(&state, thread_id, "1001").await;
    let mapped_thread = seed_thread(&state, user_id, "Mapped series 101").await;
    seed_mapped_issue(&state, mapped_thread, "101", "1001", 1).await;

    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({
                "issue_range": "101",
                "accepted_alias_numbers": ["101"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(preview.status(), StatusCode::OK);
    let bytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["alias_offers"].as_array().unwrap().len(), 1, "{body}");
    assert_eq!(
        body["default_outcome"]["added_issue_numbers"]
            .as_array()
            .unwrap()
            .len(),
        0,
        "{body}"
    );
    assert_eq!(body["default_outcome"]["can_commit"], true, "{body}");
    assert_eq!(body["expected_issue_ids"].as_array().unwrap().len(), 1);

    let created = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({
                "issue_range": "101",
                "accepted_alias_numbers": ["101"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let bytes = to_bytes(created.into_body(), 64 * 1024).await.unwrap();
    let created_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(created_body["issues"].as_array().unwrap().len(), 0);
    assert_eq!(created_body["total_count"], 1);
    assert_eq!(issue_order(&state, thread_id).await, vec!["1"]);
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
    seed_mapped_issue(&state, alpha_flight, "50", "2001", 1).await;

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
    seed_mapped_issue(&state, thread_id, "233", "3001", 2).await;
    let other = seed_thread(&state, user_id, "Daredevil (Vol. 1) duplicates").await;
    seed_mapped_issue(&state, other, "234", "3001", 1).await;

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
async fn preview_offers_alias_for_same_comic_mapped_issue_and_requires_acceptance() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-alias").await;
    let thread_id = seed_thread(&state, user_id, "Editing series").await;
    seed_issue(&state, thread_id, "1", 1).await;
    seed_series_volume(&state, thread_id, "1001").await;
    let mapped_thread = seed_thread(&state, user_id, "Mapped series 101").await;
    let mapped_issue_id = seed_mapped_issue(&state, mapped_thread, "101", "1001", 1).await;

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
async fn alias_preview_uses_both_typed_volumes_for_flat_and_nested_provider_keys() {
    let (state, token, csrf, user, _guard) = setup_user("alias-typed-volume").await;
    let target = seed_thread(&state, user, "Target").await;
    let other = seed_thread(&state, user, "Candidate").await;
    let first = seed_mapped_issue(&state, target, "1", "3001", 1).await;
    let second = seed_mapped_issue(&state, other, "2", "3001", 1).await;

    // The importer also accepts volume.id. Exercise its real normalization trigger.
    state.pool.get().await.unwrap().execute(
        "UPDATE external_identities SET metadata_json = json_build_object('volume', json_build_object('id', 3001))
         WHERE id=(SELECT external_identity_id FROM issue_external_identity_mappings WHERE issue_id=$1)",
        &[&second],
    ).await.unwrap();
    let preview = || async {
        let response = router(state.clone())
            .oneshot(authed(
                "POST",
                &format!("/api/v2/threads/{target}/issues/preview"),
                &token,
                &csrf,
                json!({"issue_range":"2"}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 256 * 1024).await.unwrap())
                .unwrap();
        body["alias_offers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|offer| offer["existing_issue_id"].clone())
            .collect::<Vec<_>>()
    };
    // Flat and nested archive keys denote the same volume, as on the legacy path.
    assert_eq!(preview().await, vec![json!(second)]);
    // Change only typed evidence. The two transitions distinguish a remaining
    // archive read on either side even though both original payloads still match.
    let change = "UPDATE comicvine_issues SET volume_comicvine_id=3002 WHERE external_identity_id=(
        SELECT external_identity_id FROM issue_external_identity_mappings WHERE issue_id=$1)";
    assert_eq!(
        state
            .pool
            .get()
            .await
            .unwrap()
            .execute(change, &[&first])
            .await
            .unwrap(),
        1
    );
    assert!(preview().await.is_empty());
    assert_eq!(
        state
            .pool
            .get()
            .await
            .unwrap()
            .execute(change, &[&second])
            .await
            .unwrap(),
        1
    );
    assert_eq!(preview().await, vec![json!(second)]);
}
