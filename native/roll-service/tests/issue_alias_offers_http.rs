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
            &[&format!("6242-{number}-{user_id}-{thread_id}"), &volume_id],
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
    seed_mapped_issue(&state, alpha_flight, user_id, "50", "2001", 1).await;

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
    seed_mapped_issue(&state, thread_id, user_id, "233", "3001", 2).await;
    let other = seed_thread(&state, user_id, "Daredevil (Vol. 1) duplicates").await;
    seed_mapped_issue(&state, other, user_id, "234", "3001", 1).await;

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
async fn accepted_alias_add_keeps_thread_issue_list_consistent() {
    // #6564: a merged (alias-accepted) issue row must stay out of the bounded
    // list read and total_count, so the expanded list and header count never
    // disagree. The accepted-alias add then reuses the offered source issue
    // and creates no physical duplicate.
    let (state, token, csrf, user_id, _guard) = setup_user("issue-6564-alias-accept").await;
    let thread_id = seed_thread(&state, user_id, "X-Men Unlimited").await;
    seed_series_volume(&state, thread_id, "3001").await;
    let canonical_id = seed_issue(&state, thread_id, "21", 1).await;
    seed_issue(&state, thread_id, "45", 2).await;
    // The invisible counted issue: a merged row pointing at the canonical
    // issue, exactly what duplicate reconciliation leaves behind. It must
    // stay out of the list and total_count.
    let merged_id = seed_issue(&state, thread_id, "1", 3).await;
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE issues SET merged_into_issue_id = $1, merged_at = NOW() WHERE id = $2",
            &[&canonical_id, &merged_id],
        )
        .await
        .unwrap();

    let listed = router(state.clone())
        .oneshot(authed(
            "GET",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(listed.status(), StatusCode::OK);
    let bytes = to_bytes(listed.into_body(), 64 * 1024).await.unwrap();
    let listed_body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(listed_body["total_count"], 2, "{listed_body}");
    let numbers: Vec<&str> = listed_body["issues"]
        .as_array()
        .expect("thread issues")
        .iter()
        .map(|issue| issue["issue_number"].as_str().expect("issue number"))
        .collect();
    assert_eq!(numbers, vec!["21", "45"], "{listed_body}");

    // Accepting an alias offer from the other series (#1 in volume 3001)
    // reuses that source issue instead of creating a physical duplicate.
    let other = seed_thread(&state, user_id, "X-Men Unlimited (alias source)").await;
    seed_mapped_issue(&state, other, user_id, "1", "3001", 1).await;
    let dbg = state.pool.get().await.unwrap();
    let v1: Vec<(String, Option<String>, i32)> = dbg
        .query(
            "SELECT ei.provider, ei.external_id, i.thread_id \
             FROM issues i JOIN issue_external_identity_mappings m ON m.issue_id=i.id \
             JOIN external_identities ei ON ei.id=m.external_identity_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    let v2: Vec<(String, String)> = dbg
        .query(
            "SELECT ei.provider, ei.external_id \
             FROM thread_external_series_mappings tesm JOIN external_identities ei ON ei.id=tesm.external_identity_id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let v3: Vec<(i32, i32, Option<i32>)> = dbg
        .query(
            "SELECT id, thread_id, merged_into_issue_id FROM issues",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    let v4: Value = dbg
        .query_one(
            "SELECT COALESCE(jsonb_agg(jsonb_build_array(provider, external_id)), '[]'::jsonb)
             FROM (
                 SELECT ei.provider, ei.external_id
                 FROM threads t
                 JOIN thread_external_series_mappings tesm
                   ON tesm.thread_id=t.id AND tesm.status='confirmed'
                 JOIN external_identities ei
                   ON ei.id=tesm.external_identity_id AND ei.entity_type='series'
                 WHERE t.id=$1 AND t.user_id=$2
                 UNION
                 SELECT ei.provider,
                        COALESCE(ei.metadata_json->>'volume_id', ei.metadata_json->'volume'->>'id', '')
                 FROM issues i
                 JOIN threads t ON t.id=i.thread_id AND t.user_id=$2
                 JOIN issue_external_identity_mappings m
                   ON m.issue_id=i.id AND m.status='confirmed'
                 JOIN external_identities ei
                   ON ei.id=m.external_identity_id AND ei.entity_type='issue'
                 WHERE i.thread_id=$1
             ) volumes",
            &[&thread_id, &user_id],
        )
        .await
        .unwrap()
        .get(0);
    let v5: Vec<(i32, String, String, bool, bool, Value, Value)> = dbg
        .query(
            "SELECT i.id, i.issue_number, t.title,
                    i.catalog_issue_id IS NOT NULL AS catalog_evidence,
                    EXISTS (
                        SELECT 1 FROM issue_external_identity_mappings m
                        WHERE m.issue_id=i.id AND m.status='confirmed'
                    ) AS mapping_evidence,
                    COALESCE((
                        SELECT jsonb_agg(jsonb_build_array(
                            ei.provider,
                            COALESCE(ei.metadata_json->>'volume_id', ei.metadata_json->'volume'->>'id', '')
                        ))
                        FROM issue_external_identity_mappings m
                        JOIN external_identities ei
                          ON ei.id=m.external_identity_id AND ei.entity_type='issue'
                        WHERE m.issue_id=i.id AND m.status='confirmed'
                    ), '[]'::jsonb) AS mapping_volumes,
                    COALESCE((
                        SELECT jsonb_agg(jsonb_build_array(ei.provider, ei.external_id))
                        FROM catalog_issues ci
                        JOIN catalog_series cs ON cs.id=ci.catalog_series_id
                        JOIN external_identities ei
                          ON ei.id=cs.canonical_external_identity_id AND ei.entity_type='series'
                        WHERE ci.id=i.catalog_issue_id
                    ), '[]'::jsonb) AS catalog_volumes
             FROM issues i
             JOIN threads t ON t.id=i.thread_id
             WHERE t.user_id=$1 AND i.thread_id<>$2 AND i.issue_number = ANY($3::text[])
             ORDER BY t.title, i.id",
            &[&user_id, &thread_id, &&["1".to_string()][..]],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5), r.get(6)))
        .collect();
    let probe = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "234-235"}),
        ))
        .await
        .unwrap();
    let pstat = probe.status();
    let pbody2 = to_bytes(probe.into_body(), 64 * 1024).await.unwrap();
    let pbody2: Value = serde_json::from_slice(&pbody2).unwrap();
    let probe2 = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "1"}),
        ))
        .await
        .unwrap();
    let s2 = probe2.status();
    let b2 = to_bytes(probe2.into_body(), 64 * 1024).await.unwrap();
    let b2: Value = serde_json::from_slice(&b2).unwrap();
    panic!("DEBUG PROBE2 {s2}: {b2}");
    let v6: Vec<(i32, String)> = dbg
        .query(
            "SELECT id, issue_number FROM issues WHERE thread_id = $1 ORDER BY position, id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let v7: Vec<(i32, String)> = dbg
        .query(
            "SELECT id, issue_number FROM issues WHERE issue_number = '1'",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    panic!("DEBUG VOLUMES: issues={v1:?} series={v2:?} issue_rows={v3:?} target={v4} candidates={v5:?} existing={v6:?} all_ones={v7:?} thread={thread_id} other={other}");
    let preview = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues/preview"),
            &token,
            &csrf,
            json!({"issue_range": "1"}),
        ))
        .await
        .unwrap();
    let pstatus = preview.status();
    let pbytes = to_bytes(preview.into_body(), 256 * 1024).await.unwrap();
    let pbody: Value = serde_json::from_slice(&pbytes).unwrap();
    panic!("DEBUG PREVIEW {pstatus}: {pbody}");
    let accepted = router(state.clone())
        .oneshot(authed(
            "POST",
            &format!("/api/v2/threads/{thread_id}/issues"),
            &token,
            &csrf,
            json!({"issue_range": "1", "accepted_alias_numbers": ["1"]}),
        ))
        .await
        .unwrap();
    let status = accepted.status();
    let bytes = to_bytes(accepted.into_body(), 64 * 1024).await.unwrap();
    let accepted_body: Value = serde_json::from_slice(&bytes).unwrap();
    if status != StatusCode::CREATED {
        panic!("DEBUG {status}: {accepted_body:?}");
    }
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        accepted_body["issues"]
            .as_array()
            .expect("no new issues")
            .len(),
        0,
        "{accepted_body}"
    );
    // The source issue is reused once; no physical duplicate was created.
    let source_rows = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT count(*) FROM issues WHERE issue_number = '1'", &[])
        .await
        .unwrap();
    assert_eq!(
        source_rows.get::<_, i64>(0),
        2,
        "the merged row plus the reused source issue"
    );
}

#[tokio::test]
async fn preview_offers_alias_for_same_comic_mapped_issue_and_requires_acceptance() {
    let (state, token, csrf, user_id, _guard) = setup_user("bprd-4654-alias").await;
    let thread_id = seed_thread(&state, user_id, "Editing series").await;
    seed_issue(&state, thread_id, "1", 1).await;
    seed_series_volume(&state, thread_id, "1001").await;
    let mapped_thread = seed_thread(&state, user_id, "Mapped series 101").await;
    let mapped_issue_id = seed_mapped_issue(&state, mapped_thread, user_id, "101", "1001", 1).await;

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
