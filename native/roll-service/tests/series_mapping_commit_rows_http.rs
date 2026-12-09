#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for approved-row revalidation on the canonical
//! `POST /api/v2/seriesMappings:preview` and `POST /api/v2/series-mapping-commits`
//! paths (#6343 / #5434 D, F). A change to an unapproved row or to the provider
//! roster must not discard valid approvals; a change to an approved row's
//! provider identity must be refused row by row, never silently substituted.
//! Hard-fail without `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
};
use bytes::Bytes;
use comicpile_roll_service::{outbound::RecordingFakeOutbound, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use tower::ServiceExt;

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);
const VOLUME_NAME: &str = "Cosmic Odyssey";
const ISSUE_COUNT: i32 = 3;

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    thread_id: i32,
    issue_ids: Vec<i32>,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

fn volume(external_id: &str) -> Value {
    json!({
        "id": external_id, "name": VOLUME_NAME,
        "publisher": {"name": "DC Comics"}, "start_year": 1988,
        "count_of_issues": ISSUE_COUNT,
        "site_detail_url": format!("https://comicvine.example/volume/{external_id}/"),
        "image": null,
    })
}

fn roster(external_id: &str, ids: &[i64]) -> Vec<Value> {
    ids.iter()
        .enumerate()
        .map(|(index, provider_id)| {
            let number = (index + 1).to_string();
            json!({
                "issue_id": provider_id,
                "issue_number": number,
                "title": format!("Issue {number}"),
                "thread_id": null,
                "thread_title": null,
                "current_mapping_status": "unresolved",
                "provider": "comicvine",
                "external_id": format!("issue-{provider_id}"),
                "classification": "unresolved",
                "_roster_only": true,
                "_provider_metadata": {"name": format!("Issue {number}"), "issue_number": number,
                                       "volume": {"id": external_id}},
            })
        })
        .collect()
}

async fn setup(pool_size: usize) -> Ctx {
    setup_with_issue_count(pool_size, ISSUE_COUNT).await
}

async fn setup_with_issue_count(pool_size: usize, issue_count: i32) -> Ctx {
    let state = test_support::test_state(pool_size)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("commit-rows-{}-{}", std::process::id(), unique_suffix());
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
                        "password": "correct-horse-battery",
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
        .unwrap()
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["access_token"].as_str().unwrap().to_owned();
    let connection = state.pool.get().await.unwrap();
    let user_id: i32 = connection
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = connection
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, manual_creator_credits, is_test, is_blocked,
                                  queue_position_is_manual, total_issues, created_at)
             VALUES ($1, $2, $3, 1, 'active', '[]'::json, false, false, false, $3, NOW())
             RETURNING id",
            &[&user_id, &VOLUME_NAME, &issue_count],
        )
        .await
        .unwrap()
        .get(0);
    let mut issue_ids = Vec::new();
    for number in 1..=issue_count {
        issue_ids.push(
            connection
                .query_one(
                    "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                     VALUES ($1, $2, $3, 'unread', NOW()) RETURNING id",
                    &[&thread_id, &number.to_string(), &number],
                )
                .await
                .unwrap()
                .get::<_, i32>(0),
        );
    }
    Ctx {
        state,
        token,
        csrf,
        thread_id,
        issue_ids,
        _guard: guard,
    }
}

async fn get(ctx: &Ctx, uri: &str) -> (StatusCode, Value) {
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

async fn request(ctx: &Ctx, uri: &str, body: Value) -> (StatusCode, Value) {
    let response = router(ctx.state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", &ctx.csrf)
                .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

async fn preview(ctx: &Ctx, external_id: &str) -> Value {
    let (status, body) = request(
        ctx,
        "/api/v2/seriesMappings:preview",
        json!({
            "origin_issue_id": ctx.issue_ids[0],
            "provider": "comicvine",
            "provider_series_external_id": external_id,
            "scope_mode": "queue_thread_bootstrap",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    body
}

fn row_id(body: &Value, issue_id: i32) -> String {
    body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["issue_id"].as_i64() == Some(i64::from(issue_id)))
        .unwrap_or_else(|| panic!("missing preview row for issue {issue_id}: {body}"))["row_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn commit(ctx: &Ctx, token: &str, key: &str, ids: Vec<String>) -> (StatusCode, Value) {
    request(
        ctx,
        "/api/v2/series-mapping-commits",
        json!({
            "preview_token": token,
            "idempotency_key": key,
            "approved_row_ids": ids,
        }),
    )
    .await
}

async fn confirmed_external_id(ctx: &Ctx, issue_id: i32) -> Option<String> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_opt(
            "SELECT e.external_id FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.issue_id = $1 AND m.status = 'confirmed'",
            &[&issue_id],
        )
        .await
        .unwrap()
        .map(|row| row.get(0))
}

#[tokio::test]
async fn unapproved_row_and_roster_changes_keep_the_approved_pair() {
    let ctx = setup(1).await;
    let volume_id = format!("6343-unapproved-{}", unique_suffix());
    test_support::install_test_volume_roster(
        &volume_id,
        volume(&volume_id),
        roster(&volume_id, &[701, 702, 703]),
    );
    let preview_body = preview(&ctx, &volume_id).await;
    let token = preview_body["preview_token"].as_str().unwrap();
    let approved = vec![
        row_id(&preview_body, ctx.issue_ids[0]),
        row_id(&preview_body, ctx.issue_ids[1]),
    ];

    // The third owned row is not approved: reclassify it and add an unowned
    // roster issue. Neither belongs to the approved set.
    {
        let connection = ctx.state.pool.get().await.unwrap();
        connection
            .execute(
                "UPDATE issues SET issue_number = '99' WHERE id = $1",
                &[&ctx.issue_ids[2]],
            )
            .await
            .unwrap();
    }
    let mut changed_roster = roster(&volume_id, &[701, 702, 703]);
    changed_roster.push(json!({
        "issue_id": 704, "issue_number": "4", "provider": "comicvine",
        "external_id": format!("{volume_id}-issue-4"), "classification": "unresolved",
        "_roster_only": true, "_provider_metadata": {"name": "Issue 4", "issue_number": "4"},
    }));
    test_support::install_test_volume_roster(&volume_id, volume(&volume_id), changed_roster);

    let (status, body) = commit(&ctx, token, "unapproved-changes-key", approved).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["confirmed_issue_ids"].as_array().unwrap().len(),
        2,
        "{body}"
    );
    assert!(
        body["refused_rows"].as_array().unwrap().is_empty(),
        "{body}"
    );
    assert_eq!(
        confirmed_external_id(&ctx, ctx.issue_ids[0])
            .await
            .as_deref(),
        Some("issue-701"),
    );
    assert_eq!(
        confirmed_external_id(&ctx, ctx.issue_ids[1])
            .await
            .as_deref(),
        Some("issue-702"),
    );
    assert_eq!(confirmed_external_id(&ctx, ctx.issue_ids[2]).await, None);
    assert_eq!(confirmed_external_id(&ctx, 704).await, None);
    test_support::clear_test_volume_roster(&volume_id);
}

#[tokio::test]
async fn changed_approved_identity_is_refused_without_substitution() {
    let ctx = setup(1).await;
    let volume_id = format!("6343-changed-{}", unique_suffix());
    test_support::install_test_volume_roster(
        &volume_id,
        volume(&volume_id),
        roster(&volume_id, &[711, 712, 713]),
    );
    let preview_body = preview(&ctx, &volume_id).await;
    let token = preview_body["preview_token"].as_str().unwrap();
    let first = row_id(&preview_body, ctx.issue_ids[0]);
    let second = row_id(&preview_body, ctx.issue_ids[1]);

    // Issue #1 now points at a different provider identity. The approved row
    // must be refused, not remapped to the new provider issue.
    test_support::install_test_volume_roster(
        &volume_id,
        volume(&volume_id),
        roster(&volume_id, &[911, 712, 713]),
    );
    let (status, body) = commit(
        &ctx,
        token,
        "changed-identity-key",
        vec![first.clone(), second.clone()],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["confirmed_issue_ids"],
        json!([ctx.issue_ids[1]]),
        "{body}"
    );
    let refused = body["refused_rows"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{body}");
    assert_eq!(refused[0]["row_id"], first);
    assert_eq!(refused[0]["issue_id"], json!(ctx.issue_ids[0]));
    assert_eq!(refused[0]["thread_id"], json!(ctx.thread_id));
    assert_eq!(refused[0]["reason_code"], "row_identity_changed");
    assert!(refused[0]["correlation_id"]
        .as_str()
        .is_some_and(|id| !id.is_empty()));
    assert_eq!(confirmed_external_id(&ctx, ctx.issue_ids[0]).await, None);
    assert_eq!(
        confirmed_external_id(&ctx, ctx.issue_ids[1])
            .await
            .as_deref(),
        Some("issue-712"),
    );

    // With no applicable row the response is a conflict, not a success receipt.
    let (status, body) = commit(&ctx, token, "changed-identity-only-key", vec![first]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(confirmed_external_id(&ctx, ctx.issue_ids[0]).await, None);
    test_support::clear_test_volume_roster(&volume_id);
}

#[tokio::test]
async fn replay_is_read_only_and_forged_inputs_write_nothing() {
    let ctx = setup(1).await;
    let volume_id = format!("6343-replay-{}", unique_suffix());
    test_support::install_test_volume_roster(
        &volume_id,
        volume(&volume_id),
        roster(&volume_id, &[721, 722, 723]),
    );
    let preview_body = preview(&ctx, &volume_id).await;
    let token = preview_body["preview_token"].as_str().unwrap();
    let rows = vec![
        row_id(&preview_body, ctx.issue_ids[0]),
        row_id(&preview_body, ctx.issue_ids[1]),
    ];
    let (status, original) = commit(&ctx, token, "replay-key", rows.clone()).await;
    assert_eq!(status, StatusCode::OK, "{original}");
    let (status, replayed) = commit(&ctx, token, "replay-key", rows.clone()).await;
    assert_eq!(status, StatusCode::OK, "{replayed}");
    assert_eq!(
        original, replayed,
        "replay must return the original receipt"
    );

    // Forged row id, duplicate rows and a tampered token fail closed.
    let mut forged = rows.clone();
    forged.push("issue:999999".to_owned());
    let (status, body) = commit(&ctx, token, "forged-key", forged).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body) = commit(
        &ctx,
        token,
        "duplicate-key",
        vec![rows[0].clone(), rows[0].clone()],
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let tampered = format!("{}x", &token[..token.len() - 1]);
    let (status, body) = commit(&ctx, &tampered, "tampered-key", rows.clone()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");

    let count: i64 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT count(*) FROM issue_external_identity_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 2, "only the original commit wrote mappings");
    test_support::clear_test_volume_roster(&volume_id);
}

#[tokio::test]
async fn reclassified_approved_row_is_refused_without_blocking_its_sibling() {
    let ctx = setup(1).await;
    let volume_id = format!("6343-reclassified-{}", unique_suffix());
    test_support::install_test_volume_roster(
        &volume_id,
        volume(&volume_id),
        roster(&volume_id, &[751, 752, 753]),
    );
    let preview_body = preview(&ctx, &volume_id).await;
    let token = preview_body["preview_token"].as_str().unwrap();
    let first = row_id(&preview_body, ctx.issue_ids[0]);
    let second = row_id(&preview_body, ctx.issue_ids[1]);

    // A second, unapproved local #1 makes the approved #1 ambiguous. Its
    // provider identity is not remapped and the still-valid #2 is committed.
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
             VALUES ($1, '01', 99, 'unread', NOW())",
            &[&ctx.thread_id],
        )
        .await
        .unwrap();
    let (status, body) = commit(
        &ctx,
        token,
        "reclassified-key",
        vec![first.clone(), second.clone()],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["confirmed_issue_ids"],
        json!([ctx.issue_ids[1]]),
        "{body}"
    );
    let refused = body["refused_rows"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{body}");
    assert_eq!(refused[0]["row_id"], first);
    assert_eq!(refused[0]["reason_code"], "row_not_approvable");
    assert_eq!(confirmed_external_id(&ctx, ctx.issue_ids[0]).await, None);
    assert_eq!(
        confirmed_external_id(&ctx, ctx.issue_ids[1])
            .await
            .as_deref(),
        Some("issue-752")
    );
    test_support::clear_test_volume_roster(&volume_id);
}

#[tokio::test]
async fn partial_commit_persists_every_identity_and_every_available_cover() {
    // #6346: 99 approved rows carry provider artwork and one does not. All 100
    // identities must persist, the 99 covers must be readable from the Queue,
    // and the remaining issue must be reported with its own reason instead of
    // failing or rolling back the commit.
    let ctx = setup_with_issue_count(1, 100).await;
    let volume_id = format!("6346-partial-{}", unique_suffix());
    let provider_ids: Vec<i64> = (1..=100).map(|number| 10_000 + number).collect();
    let mut roster_rows = roster(&volume_id, &provider_ids);
    for (index, row) in roster_rows.iter_mut().enumerate() {
        // Real ComicVine issue identities are numeric; the shared cover
        // hydrator accepts only those.
        row["external_id"] = json!(provider_ids[index].to_string());
        // The last approved issue has no provider artwork at all.
        if index < 99 {
            row["_provider_metadata"]["image"] = json!({
                "original_url": format!("https://cv.example/6346-{}.jpg", index + 1)
            });
        }
    }
    test_support::install_test_volume_roster(&volume_id, volume(&volume_id), roster_rows);

    let preview_body = preview(&ctx, &volume_id).await;
    assert_eq!(
        preview_body["counts"]["safe_exact_match"], 100,
        "{preview_body}"
    );
    let approved: Vec<String> = ctx
        .issue_ids
        .iter()
        .map(|issue_id| row_id(&preview_body, *issue_id))
        .collect();

    // Every issue starts artless, so the 99 available covers must lower this
    // count by exactly 99 and leave only the genuinely artless issue.
    let (status, before_queue) = get(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK, "{before_queue}");
    let before_thread = before_queue["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["title"] == VOLUME_NAME)
        .expect("seeded thread is in the Queue");
    let before_missing = before_thread["maintenance"]["missing_cover_issue_count"]
        .as_i64()
        .unwrap();
    assert_eq!(before_missing, 100, "{before_queue}");

    let previous_key = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let fake = ctx
        .state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state installs the recording fake");
    // The one missing cover gets one bounded exact-issue lookup; the provider
    // answers with no artwork, which is a row outcome rather than an error.
    fake.push_ok(
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(json!({"status_code": 1, "results": []}).to_string()),
    );
    let token = preview_body["preview_token"].as_str().unwrap().to_owned();
    let (status, body) = commit(&ctx, &token, "partial-cover-key", approved).await;
    match previous_key {
        Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["confirmed_issue_ids"].as_array().unwrap().len(),
        100,
        "{body}"
    );
    assert!(
        body["refused_rows"].as_array().unwrap().is_empty(),
        "{body}"
    );
    let cover_outcomes = body["cover_outcomes"].as_array().unwrap();
    assert_eq!(cover_outcomes.len(), 100, "{body}");
    assert_eq!(
        cover_outcomes
            .iter()
            .filter(|outcome| outcome["status"] == "saved")
            .count(),
        99,
        "{body}"
    );
    let unresolved: Vec<&Value> = cover_outcomes
        .iter()
        .filter(|outcome| outcome["status"] == "unresolved")
        .collect();
    assert_eq!(unresolved.len(), 1, "{body}");
    assert_eq!(unresolved[0]["reason_code"], "provider_has_no_artwork");
    assert_eq!(
        body["hydration_queued_issue_ids"],
        json!([unresolved[0]["issue_id"].clone()])
    );
    // Exactly one batched provider request for the one missing cover.
    assert_eq!(fake.calls().len(), 1);

    let conn = ctx.state.pool.get().await.unwrap();
    let mapping_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count, 100);
    let cover_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'
               AND COALESCE(e.metadata_json::jsonb->>'primary_image', '') <> ''",
            &[&ctx.thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(cover_count, 99);
    drop(conn);

    let (status, queue) = get(&ctx, "/api/v2/threads?browse=missing_cover").await;
    assert_eq!(status, StatusCode::OK, "{queue}");
    let thread = queue["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|thread| thread["title"] == VOLUME_NAME)
        .expect("committed series remains in the missing-cover filter for its one artless issue");
    assert!(
        thread["series_cover_image_url"]
            .as_str()
            .is_some_and(|cover| cover.starts_with("https://cv.example/6346-")),
        "the committed cover is visible through the Queue row: {queue}"
    );
    assert_eq!(thread["maintenance"]["unmapped_issue_count"], 0, "{queue}");
    assert_eq!(
        thread["maintenance"]["mapped_missing_cover_count"], 1,
        "{queue}"
    );
    let after_missing = thread["maintenance"]["missing_cover_issue_count"]
        .as_i64()
        .unwrap();
    assert_eq!(after_missing, 1, "{queue}");
    assert_eq!(before_missing - after_missing, 99);
    test_support::clear_test_volume_roster(&volume_id);
}

#[tokio::test]
async fn concurrent_distinct_approvals_each_persist_their_row() {
    let ctx = setup(2).await;
    let volume_id = format!("6343-concurrent-{}", unique_suffix());
    test_support::install_test_volume_roster(
        &volume_id,
        volume(&volume_id),
        roster(&volume_id, &[731, 732, 733]),
    );
    let preview_body = preview(&ctx, &volume_id).await;
    let token = preview_body["preview_token"].as_str().unwrap();
    let first = row_id(&preview_body, ctx.issue_ids[0]);
    let second = row_id(&preview_body, ctx.issue_ids[1]);
    let (one, two) = tokio::join!(
        commit(&ctx, token, "concurrent-first", vec![first]),
        commit(&ctx, token, "concurrent-second", vec![second]),
    );
    assert_eq!(one.0, StatusCode::OK, "{}", one.1);
    assert_eq!(two.0, StatusCode::OK, "{}", two.1);
    assert!(confirmed_external_id(&ctx, ctx.issue_ids[0])
        .await
        .is_some());
    assert!(confirmed_external_id(&ctx, ctx.issue_ids[1])
        .await
        .is_some());
    assert_eq!(confirmed_external_id(&ctx, ctx.issue_ids[2]).await, None);
    test_support::clear_test_volume_roster(&volume_id);
}
