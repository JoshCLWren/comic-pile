#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Handler-level HTTP regressions for the canonical Thread write resources
//! (#5703): `PATCH /api/v2/threads/{thread_id}` and the retired
//! `DELETE /api/v2/threads/{thread_id}` (#6742).

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup(prefix: &str) -> Ctx {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-thread-v2-secret".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn register_user(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    comicpile_roll_service::test_support::seeded_user::seed_user(state, username).await
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn authed(method: &str, uri: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn call(ctx: &Ctx, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    send(&ctx.state, authed(method, uri, &ctx.token, &ctx.csrf, body)).await
}

async fn seed_thread(ctx: &Ctx, user_id: i32, title: &str) -> i32 {
    let conn = ctx.state.pool.get().await.unwrap();
    let id: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position,
                                  status, notes, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 3, $3, 'active', 'saved notes', false, false, false, NOW())
             RETURNING id",
            &[&user_id, &title, &user_id],
        )
        .await
        .unwrap()
        .get(0);
    // Credits live in the typed table (#7776), not the legacy JSON column.
    let credits = json!([{"name": "Jane Doe", "roles": ["Writer"]}]);
    let sync = "SELECT public.thread_manual_credits_sync($1, $2::json)";
    conn.execute(sync, &[&id, &credits]).await.unwrap();
    id
}

async fn stored(ctx: &Ctx, thread_id: i32) -> Option<(String, Option<String>, Value)> {
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .query_opt(
            "SELECT title, notes, public.thread_manual_credits_json(id) FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
}

#[tokio::test]
async fn patch_preserves_omitted_fields_and_clears_explicit_null_notes() {
    let ctx = setup("v2patch").await;
    let thread = seed_thread(&ctx, ctx.user_id, "Original").await;
    let uri = format!("/api/v2/threads/{thread}");

    let (status, body) = call(&ctx, "PATCH", &uri, Some(json!({"title": "Renamed"}))).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["title"], "Renamed");
    let (title, notes, credits) = stored(&ctx, thread).await.unwrap();
    assert_eq!(title, "Renamed");
    assert_eq!(notes.as_deref(), Some("saved notes"));
    assert_eq!(credits, json!([{"name": "Jane Doe", "roles": ["Writer"]}]));

    let (status, body) = call(&ctx, "PATCH", &uri, Some(json!({"notes": null}))).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let (title, notes, credits) = stored(&ctx, thread).await.unwrap();
    assert_eq!(title, "Renamed");
    assert_eq!(notes, None);
    assert_eq!(credits, json!([{"name": "Jane Doe", "roles": ["Writer"]}]));
}

#[tokio::test]
async fn patch_owner_can_edit_creator_credits_and_mask_clears_them() {
    let ctx = setup("v2credits").await;
    let thread = seed_thread(&ctx, ctx.user_id, "Credits").await;
    let uri = format!("/api/v2/threads/{thread}");

    let (status, body) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({
            "manual_creator_credits": [
                {"name": "  Alan   Moore ", "roles": ["Writer", "Writer"]}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(
        body["manual_creator_credits"],
        json!([{"name": "Alan Moore", "roles": ["Writer"]}])
    );

    let (status, _body) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({"update_mask": ["manual_creator_credits"]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored(&ctx, thread).await.unwrap().2, json!([]));
}

#[tokio::test]
async fn patch_stale_expected_precondition_returns_409_and_writes_nothing() {
    let ctx = setup("v2stale").await;
    let thread = seed_thread(&ctx, ctx.user_id, "Committed").await;
    let uri = format!("/api/v2/threads/{thread}");

    let (status, body) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({
            "title": "Should not land",
            "expected": {"title": "Stale title", "notes": "saved notes"}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(body["detail"]["code"], "thread_edit_conflict");
    assert_eq!(body["detail"]["current"]["title"], "Committed");
    let (title, notes, _) = stored(&ctx, thread).await.unwrap();
    assert_eq!(title, "Committed");
    assert_eq!(notes.as_deref(), Some("saved notes"));
}

#[tokio::test]
async fn patch_and_delete_reject_cross_account_writes() {
    let ctx = setup("v2owner").await;
    let thread = seed_thread(&ctx, ctx.user_id, "Owned").await;
    let (other_token, other_csrf, _other_user) = register_user(
        &ctx.state,
        &format!("v2other-{}-{}", std::process::id(), unique_suffix()),
    )
    .await;
    let uri = format!("/api/v2/threads/{thread}");

    let (status, body) = send(
        &ctx.state,
        authed(
            "PATCH",
            &uri,
            &other_token,
            &other_csrf,
            Some(json!({"title": "Nope"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    let (status, body) = send(
        &ctx.state,
        authed("DELETE", &uri, &other_token, &other_csrf, None),
    )
    .await;
    // Series delete is retired (#6742): the method is not registered.
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body:?}");
    assert!(stored(&ctx, thread).await.is_some());
}

#[tokio::test]
async fn delete_v2_is_retired_and_keeps_the_thread_and_its_dependents() {
    // #6742: deleting a series used to remove its issues, reading events,
    // ratings, reading-order items and Reading List membership. The method is
    // no longer registered, so nothing is written and the thread stays usable.
    let ctx = setup("v2delete").await;
    let thread = seed_thread(&ctx, ctx.user_id, "Keep me").await;
    let uri = format!("/api/v2/threads/{thread}");
    let conn = ctx.state.pool.get().await.unwrap();
    let issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, read_at, created_at, position)
             VALUES ($1, '1', 'read', NOW(), NOW(), 1) RETURNING id",
            &[&thread],
        )
        .await
        .unwrap()
        .get(0);
    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, rating)
             VALUES ('rate', NOW(), $1, $2, $3, 4.5::float8) RETURNING id",
            &[&ctx.user_id, &thread, &issue_id],
        )
        .await
        .unwrap()
        .get(0);
    let order_id: i32 = conn
        .query_one(
            "INSERT INTO reading_orders (name, user_id) VALUES ('Keep fixture', $1) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO reading_order_items (reading_order_id, thread_id, position)
         VALUES ($1, $2, 1)",
        &[&order_id, &thread],
    )
    .await
    .unwrap();
    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, created_at, updated_at)
             VALUES ($1, 'Keep fixture list', NOW(), NOW()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
         VALUES ($1, $2, 1, NOW())",
        &[&list_id, &issue_id],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = call(&ctx, "DELETE", &uri, None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body:?}");
    assert!(stored(&ctx, thread).await.is_some());

    let conn = ctx.state.pool.get().await.unwrap();
    let kept = conn
        .query_one(
            "SELECT (SELECT count(*) FROM issues WHERE id = $1),
                    (SELECT rating FROM events WHERE id = $2 AND issue_id = $1),
                    (SELECT count(*) FROM reading_order_items WHERE thread_id = $3),
                    (SELECT count(*) FROM custom_cbl_entries WHERE issue_id = $1),
                    (SELECT count(*) FROM events WHERE user_id = $4 AND type = 'delete')",
            &[&issue_id, &event_id, &thread, &ctx.user_id],
        )
        .await
        .unwrap();
    assert_eq!(kept.get::<_, i64>(0), 1, "issue kept");
    assert_eq!(
        kept.get::<_, Option<f64>>(1),
        Some(4.5),
        "rating kept on its issue"
    );
    assert_eq!(kept.get::<_, i64>(2), 1, "reading-order item kept");
    assert_eq!(kept.get::<_, i64>(3), 1, "reading-list membership kept");
    assert_eq!(kept.get::<_, i64>(4), 0, "no delete audit event");
    drop(conn);

    let (status, body) = call(&ctx, "PATCH", &uri, Some(json!({"title": "Still here"}))).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
}

/// Read-only Queue revisits must return the same ids, order and totals, and
/// every rendered row must be a member of the set the totals count (#3604).
///
/// Ties in `queue_position` are intentional here: the deterministic `id`
/// tie-breaker is what keeps repeated reads stable. The second half seeds an
/// invalid active row at position 0 to prove rows and totals cannot diverge.
#[tokio::test]
async fn repeated_queue_reads_are_stable_and_share_membership_with_totals() {
    let ctx = setup("v2queue-stability").await;
    let first = seed_thread(&ctx, ctx.user_id, "First").await;
    let second = seed_thread(&ctx, ctx.user_id, "Second").await;
    let uri = "/api/v2/threads?sort=position&page_size=50";
    let snap = |b: &Value| -> (Vec<i64>, i64, i64) {
        let ids = b["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect();
        (
            ids,
            b["active_count"].as_i64().unwrap(),
            b["filtered_count"].as_i64().unwrap(),
        )
    };
    let mut baseline = None;
    // Baseline read plus repeats: every read must be identical. The count
    // is the scenario shape, not a wait bound.
    const STABILITY_READS: usize = 3;
    for _ in 0..STABILITY_READS {
        let (status, body) = call(&ctx, "GET", uri, None).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        let got = snap(&body);
        if let Some(exp) = &baseline {
            assert_eq!(&got, exp);
        } else {
            baseline = Some(got);
        }
    }
    assert_eq!(baseline.unwrap(), (vec![first as i64, second as i64], 2, 2));
    let conn = ctx.state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE threads SET queue_position = 0 WHERE id = $1",
        &[&second],
    )
    .await
    .unwrap();
    drop(conn);
    let (status, body) = call(&ctx, "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(snap(&body), (vec![first as i64], 1, 1));
}

#[tokio::test]
async fn get_thread_detail_v2_returns_owner_scoped_contract() {
    let ctx = setup("v2getdetail").await;
    let t = seed_thread(&ctx, ctx.user_id, "Saga").await;
    let c = ctx.state.pool.get().await.unwrap();
    c.execute("WITH i AS (INSERT INTO issues (thread_id,issue_number,status,created_at,position) VALUES ($1,'1','unread',NOW(),1) RETURNING id) UPDATE threads SET is_blocked=true,next_unread_issue_id=(SELECT id FROM i) WHERE id=$1", &[&t]).await.unwrap();
    let (s, b) = call(&ctx, "GET", &format!("/api/v2/threads/{t}"), None).await;
    assert_eq!(
        (s, b["is_blocked"].as_bool()),
        (StatusCode::OK, Some(false))
    );
    let (s, _) = call(&ctx, "GET", "/api/v2/threads/999999", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------------
// PATCH update_mask acceptance tests (contract gap fixes)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn patch_accepts_comma_separated_mask_and_clears_masked_fields() {
    let ctx = setup("v2mask").await;
    let thread_id = seed_thread(&ctx, ctx.user_id, "Original Series").await;
    let uri = format!("/api/v2/threads/{thread_id}");

    // First, verify the thread is seeded with notes and credits
    let (_, notes, credits) = stored(&ctx, thread_id).await.expect("thread should exist");
    assert_eq!(notes.as_deref(), Some("saved notes"));
    assert_eq!(credits, json!([{"name": "Jane Doe", "roles": ["Writer"]}]));

    // Test comma-separated string form
    let (status1, body1) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({
            "title": "Renamed",
            "update_mask": " title, notes "
        })),
    )
    .await;
    assert_eq!(status1, StatusCode::OK, "{body1:?}");
    assert_eq!(body1["title"], "Renamed");

    // Verify notes was cleared (masked but absent from body)
    let (title, notes, credits) = stored(&ctx, thread_id).await.unwrap();
    assert_eq!(title, "Renamed");
    assert_eq!(notes, None); // notes was masked and not in body, so cleared
    assert_eq!(credits, json!([{"name": "Jane Doe", "roles": ["Writer"]}])); // credits unchanged
}

#[tokio::test]
async fn patch_empty_or_omitted_mask_preserves_omitted_fields() {
    let ctx = setup("v2mask-preserve").await;
    let thread_id = seed_thread(&ctx, ctx.user_id, "Preserve Test").await;
    let uri = format!("/api/v2/threads/{thread_id}");

    // Test omitted mask - should preserve omitted fields
    let (status1, _) = call(&ctx, "PATCH", &uri, Some(json!({"title": "Renamed"}))).await;
    assert_eq!(status1, StatusCode::OK);
    let (title1, notes1, _) = stored(&ctx, thread_id).await.unwrap();
    assert_eq!(title1, "Renamed");
    assert_eq!(notes1, Some("saved notes".to_string())); // notes preserved

    // Test empty string mask - should be presence-based, like omitted
    let (status2, _) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({"title": "Renamed 2", "update_mask": ""})),
    )
    .await;
    assert_eq!(status2, StatusCode::OK);
    let (title2, notes2, _) = stored(&ctx, thread_id).await.unwrap();
    assert_eq!(title2, "Renamed 2");
    assert_eq!(notes2, Some("saved notes".to_string())); // notes preserved

    // Test empty array mask - should be presence-based, like omitted
    let (status3, _) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({"title": "Renamed 3", "update_mask": []})),
    )
    .await;
    assert_eq!(status3, StatusCode::OK);
    let (title3, notes3, _) = stored(&ctx, thread_id).await.unwrap();
    assert_eq!(title3, "Renamed 3");
    assert_eq!(notes3, Some("saved notes".to_string())); // notes preserved
}

#[tokio::test]
async fn patch_rejects_bad_mask_without_writing() {
    let ctx = setup("v2mask-bad").await;
    let thread_id = seed_thread(&ctx, ctx.user_id, "Bad Mask Test").await;
    let uri = format!("/api/v2/threads/{thread_id}");

    // Store the original state
    let (orig_title, orig_notes, orig_credits) = stored(&ctx, thread_id).await.unwrap();

    // Test explicit null update_mask - should return 422 with list_type error
    let (status1, body1) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({"title": "Should not land", "update_mask": null})),
    )
    .await;
    assert_eq!(status1, StatusCode::UNPROCESSABLE_ENTITY, "{body1:?}");
    assert_eq!(body1["errors"][0]["field"], "body.update_mask");
    assert_eq!(body1["errors"][0]["type"], "list_type");

    // Verify row unchanged
    let (title1, notes1, credits1) = stored(&ctx, thread_id).await.unwrap();
    assert_eq!(title1, orig_title);
    assert_eq!(notes1, orig_notes);
    assert_eq!(credits1, orig_credits);

    // Test unsupported field in mask - should return 422
    let (status2, body2) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({"title": "Should not land", "update_mask": ["format"]})),
    )
    .await;
    assert_eq!(status2, StatusCode::UNPROCESSABLE_ENTITY, "{body2:?}");
    assert_eq!(body2["errors"][0]["field"], "body.update_mask");
    assert_eq!(body2["errors"][0]["type"], "value_error");

    // Test non-string array item - should return 422
    let (status3, body3) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({"title": "Should not land", "update_mask": ["title", 1]})),
    )
    .await;
    assert_eq!(status3, StatusCode::UNPROCESSABLE_ENTITY, "{body3:?}");
    assert_eq!(body3["errors"][0]["field"], "body.update_mask");
    assert_eq!(body3["errors"][0]["type"], "string_type");

    // Verify row unchanged
    let (title3, notes3, credits3) = stored(&ctx, thread_id).await.unwrap();
    assert_eq!(title3, orig_title);
    assert_eq!(notes3, orig_notes);
    assert_eq!(credits3, orig_credits);
}

#[tokio::test]
async fn patch_rejects_non_object_creator_credits_without_writing() {
    let ctx = setup("v2credits-bad").await;
    let thread_id = seed_thread(&ctx, ctx.user_id, "Bad Credits Test").await;
    let uri = format!("/api/v2/threads/{thread_id}");

    // Store the original state
    let (orig_title, orig_notes, orig_credits) = stored(&ctx, thread_id).await.unwrap();

    // Test PATCH with non-object creator credit - should return 422
    let (status, body) = call(
        &ctx,
        "PATCH",
        &uri,
        Some(json!({
            "title": "Should not land",
            "manual_creator_credits": [42]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body:?}");
    assert_eq!(body["errors"][0]["field"], "body.manual_creator_credits.0");
    assert_eq!(body["errors"][0]["type"], "dict_type");

    // Verify row unchanged
    let (title, notes, credits) = stored(&ctx, thread_id).await.unwrap();
    assert_eq!(title, orig_title);
    assert_eq!(notes, orig_notes);
    assert_eq!(credits, orig_credits);
}
