#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6511: Roll tag filters applied in the canonical eligibility evaluator.

#[path = "support/roll_tag_filters.rs"]
mod support;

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

static NEXT_TEST_CLIENT: AtomicUsize = AtomicUsize::new(1);

struct Ctx {
    state: Arc<AppState>,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

impl Ctx {
    async fn new() -> Self {
        let url = test_support::database_url().await;
        let state = Arc::new(test_support::test_app_state(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-tag-pool-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("4".into()),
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
        Self {
            state,
            _guard: guard,
        }
    }

    async fn register(&self, username: &str) -> (String, String) {
        let response = router(self.state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v2/auth/register")
                    .header(
                        "x-forwarded-for",
                        format!("2001:db8::{:x}", NEXT_TEST_CLIENT.fetch_add(1, Ordering::Relaxed)),
                    )
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"username": username, "email": format!("{username}@example.com"), "password": "correct-horse-battery"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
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
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        (body["access_token"].as_str().unwrap().to_owned(), csrf)
    }

    async fn user_id(&self, username: &str) -> i32 {
        let client = self.state.pool.get().await.unwrap();
        let row = client
            .query_one("SELECT id FROM users WHERE username = $1", &[&username])
            .await
            .unwrap();
        row.get(0)
    }

    async fn insert_global_tag(&self, name: &str) -> i32 {
        let client = self.state.pool.get().await.unwrap();
        let normalized = name.to_lowercase();
        client
            .query_one(
                "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
                 VALUES ($1,$2,'global',NULL,'red',NOW(),NOW()) RETURNING id",
                &[&name, &normalized],
            )
            .await
            .unwrap()
            .get(0)
    }

    async fn create_thread(&self, user_id: i32, title: &str, queue_position: i32) -> i32 {
        let client = self.state.pool.get().await.unwrap();
        client
            .query_one(
                "INSERT INTO threads (user_id, title, issues_remaining, queue_position, total_issues, reading_progress, status, is_blocked)
                 VALUES ($1,$2,1,$3,1,'0%','active',false) RETURNING id",
                &[&user_id, &title, &queue_position],
            )
            .await
            .unwrap()
            .get(0)
    }

    async fn create_issue(&self, thread_id: i32, number: &str, position: i32) -> i32 {
        let client = self.state.pool.get().await.unwrap();
        let issue_id: i32 = client
            .query_one(
                "INSERT INTO issues (thread_id, position, status, issue_number, created_at)
                 VALUES ($1,$2,'unread',$3,NOW()) RETURNING id",
                &[&thread_id, &position, &number],
            )
            .await
            .unwrap()
            .get(0);
        client
            .execute(
                "UPDATE threads SET next_unread_issue_id = $1, issues_remaining = 1, total_issues = 1 WHERE id = $2",
                &[&issue_id, &thread_id],
            )
            .await
            .unwrap();
        issue_id
    }

    async fn assign_tag(&self, tag_id: i32, target_type: &str, target_id: i32) {
        let client = self.state.pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO tag_assignments (tag_id, target_type, target_id, created_at)
                 VALUES ($1,$2,$3,NOW()) ON CONFLICT DO NOTHING",
                &[&tag_id, &target_type, &target_id],
            )
            .await
            .unwrap();
    }

    async fn put_filters(&self, token: &str, csrf: &str, payload: Value) -> (StatusCode, Value) {
        let response = router(self.state.clone())
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/v2/roll/tagFilters")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header("x-csrf-token", csrf)
                    .header(header::COOKIE, format!("csrf_token={csrf}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        json_body(response).await
    }

    async fn get_json(&self, token: &str, uri: &str) -> (StatusCode, Value) {
        let response = router(self.state.clone())
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        json_body(response).await
    }

    async fn post_json(
        &self,
        token: &str,
        csrf: &str,
        uri: &str,
        payload: Value,
    ) -> (StatusCode, Value) {
        self.write_json("POST", token, csrf, uri, payload).await
    }

    async fn patch_json(
        &self,
        token: &str,
        csrf: &str,
        uri: &str,
        payload: Value,
    ) -> (StatusCode, Value) {
        self.write_json("PATCH", token, csrf, uri, payload).await
    }

    async fn write_json(
        &self,
        method: &str,
        token: &str,
        csrf: &str,
        uri: &str,
        payload: Value,
    ) -> (StatusCode, Value) {
        let response = router(self.state.clone())
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header("x-csrf-token", csrf)
                    .header(header::COOKIE, format!("csrf_token={csrf}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        json_body(response).await
    }
}

async fn json_body(response: axum::response::Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes)
        .unwrap_or(json!({"_raw": String::from_utf8_lossy(&bytes).to_string()}));
    (status, body)
}

fn sorted(mut v: Vec<i32>) -> Vec<i32> {
    v.sort();
    v
}

#[tokio::test]
async fn roll_tag_filters_apply_in_canonical_eligibility() {
    let ctx = Ctx::new().await;
    let username = format!("rtp-{}", std::process::id());
    let (token, csrf) = ctx.register(&username).await;
    let uid = ctx.user_id(&username).await;

    let tag_a = ctx.insert_global_tag("Action").await;
    let tag_b = ctx.insert_global_tag("Drama").await;

    let t1 = ctx.create_thread(uid, "Saga", 1).await;
    let i1 = ctx.create_issue(t1, "1", 1).await;
    let t2 = ctx.create_thread(uid, "Watchmen", 2).await;
    let i2 = ctx.create_issue(t2, "1", 1).await;
    let t3 = ctx.create_thread(uid, "Bone", 3).await;
    let i3 = ctx.create_issue(t3, "1", 1).await;

    // tag A on issue 1 directly, tag B on issue 2 directly
    ctx.assign_tag(tag_a, "Issue", i1).await;
    ctx.assign_tag(tag_b, "Issue", i2).await;

    // Neutral (no filter) => all eligible
    let (s, body) = ctx
        .get_json(&token, "/api/v2/roll/eligible-issue-ids")
        .await;
    assert_eq!(s, StatusCode::OK, "neutral eligible: {body}");
    assert_eq!(
        sorted(support::ids_from_response(&body, "issue_ids")),
        sorted(vec![i1, i2, i3])
    );
    assert_eq!(body["pool_reason"], "ready");
    let planned_issues: Vec<i32> = body["face_plan"]["faces"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|face| face["kind"] == "comic")
        .map(|face| face["issue_id"].as_i64().unwrap() as i32)
        .collect();
    assert_eq!(
        planned_issues,
        support::ids_from_response(&body, "issue_ids"),
        "the typed plan keeps the reported comic order"
    );

    // ANY include [A] => only i1
    let (s, _) = ctx
        .put_filters(
            &token,
            &csrf,
            json!({"include_mode":"any","include_tag_ids":[tag_a],"exclude_tag_ids":[]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, body) = ctx
        .get_json(&token, "/api/v2/roll/eligible-issue-ids")
        .await;
    assert_eq!(s, StatusCode::OK, "any: {body}");
    assert_eq!(support::ids_from_response(&body, "issue_ids"), vec![i1]);
    assert_eq!(body["pool_reason"], "ready");
    assert_eq!(body["face_plan"]["comic_count"], 1);
    assert_eq!(
        body["face_plan"]["faces"].as_array().unwrap().len(),
        1,
        "one comic is Read Now with no action faces"
    );

    // ALL include [A,B] => none (no issue has both) => filtered-out empty pool reason
    let (s, _) = ctx
        .put_filters(
            &token,
            &csrf,
            json!({"include_mode":"all","include_tag_ids":[tag_a, tag_b],"exclude_tag_ids":[]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, body) = ctx
        .get_json(&token, "/api/v2/roll/eligible-issue-ids")
        .await;
    assert_eq!(s, StatusCode::OK, "all: {body}");
    assert!(support::ids_from_response(&body, "issue_ids").is_empty());
    assert_eq!(body["pool_reason"], "all_filtered_out");
    assert!(body["face_plan"]["faces"].as_array().unwrap().is_empty());

    // exclude wins: include ANY [A] but exclude [A] => i1 removed
    let (s, _) = ctx
        .put_filters(
            &token,
            &csrf,
            json!({"include_mode":"any","include_tag_ids":[tag_a],"exclude_tag_ids":[tag_a]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, body) = ctx
        .get_json(&token, "/api/v2/roll/eligible-issue-ids")
        .await;
    assert_eq!(s, StatusCode::OK, "exclude wins: {body}");
    assert!(support::ids_from_response(&body, "issue_ids").is_empty());
    assert_eq!(body["pool_reason"], "all_filtered_out");

    // Inherited global tag: assign tag B to thread 3 (not issue) and include ANY [B]
    ctx.assign_tag(tag_b, "Thread", t3).await;
    let (s, _) = ctx
        .put_filters(
            &token,
            &csrf,
            json!({"include_mode":"any","include_tag_ids":[tag_b],"exclude_tag_ids":[]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, body) = ctx
        .get_json(&token, "/api/v2/roll/eligible-issue-ids")
        .await;
    assert_eq!(s, StatusCode::OK, "inherited: {body}");
    assert_eq!(
        sorted(support::ids_from_response(&body, "issue_ids")),
        sorted(vec![i2, i3])
    );

    // eligible ids identical across eligible-issue-ids, die-state and offer
    let (s, eligible) = ctx
        .get_json(&token, "/api/v2/roll/eligible-issue-ids")
        .await;
    assert_eq!(s, StatusCode::OK);
    let eligible_ids = support::ids_from_response(&eligible, "issue_ids");
    let eligible_die = eligible["die"].as_i64().unwrap() as i32;
    let (s, die_state) = ctx.get_json(&token, "/api/v2/roll/die-state").await;
    assert_eq!(s, StatusCode::OK, "die-state: {die_state}");
    let die = die_state["die"].as_i64().unwrap() as i32;
    assert_eq!(die, eligible_die);
    let client = ctx.state.pool.get().await.unwrap();
    client
        .execute(
            "INSERT INTO sessions (started_at, start_die, user_id) VALUES (NOW(), 6, $1)",
            &[&uid],
        )
        .await
        .unwrap();
    drop(client);
    let (s, offer) = ctx
        .post_json(
            &token,
            &csrf,
            "/api/v2/roll/offer",
            json!({"idempotency_key":"pool-test-offer-1","snoozed_thread_ids":[]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "offer: {offer}");
    let offered_issue = offer["issue_id"].as_i64().unwrap() as i32;
    let offer_die = offer["die_size"].as_i64().unwrap() as i32;
    assert_eq!(offer_die, die);
    assert!(
        eligible_ids.contains(&offered_issue),
        "offered issue {offered_issue} not in {eligible_ids:?}"
    );
    assert_eq!(
        offer["result"], offer["direct_face"],
        "result keeps its existing direct-face meaning"
    );
    assert!(!offer["face_landings"].as_array().unwrap().is_empty());

    // After filter change, offered issue remains finishable. The offered issue
    // carries tag B, so switching to tag A filters it out of the pool.
    let (s, _) = ctx
        .put_filters(
            &token,
            &csrf,
            json!({"include_mode":"any","include_tag_ids":[tag_a],"exclude_tag_ids":[]}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    // A filtered-out offered issue remains rateable through the manual PATCH.
    let (s, rate_body) = ctx
        .patch_json(
            &token,
            &csrf,
            &format!("/api/v2/issues/{offered_issue}"),
            json!({"rating":4.0,"idempotency_key":"pool-test-rate-offered-1"}),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::OK,
        "rate offered issue after filter change: {s} {rate_body}"
    );
    // Mark the offered issue as read (manual mark read must not be restricted).
    let (s, mark_body) = ctx
        .post_json(
            &token,
            &csrf,
            &format!("/api/v2/issues/{offered_issue}/read-markers"),
            json!({}),
        )
        .await;
    assert!(
        s == StatusCode::OK || s == StatusCode::NO_CONTENT,
        "mark read offered issue after filter change: {s} {mark_body}"
    );

    // Manual read/mark on a filtered-out issue succeeds.
    // Under include-any [tag_a], issues without tag_a are filtered out.
    let filtered_out = if offered_issue == i2 { i3 } else { i2 };
    let (s, mark_body) = ctx
        .post_json(
            &token,
            &csrf,
            &format!("/api/v2/issues/{filtered_out}/read-markers"),
            json!({}),
        )
        .await;
    assert!(
        s == StatusCode::OK || s == StatusCode::NO_CONTENT,
        "mark read filtered-out issue: {s} {mark_body}"
    );
    // Manual rate is also unrestricted: filter changes never gate issue actions.
    let (s, rate_body) = ctx
        .patch_json(
            &token,
            &csrf,
            &format!("/api/v2/issues/{filtered_out}"),
            json!({"rating":3.5,"idempotency_key":"pool-test-rate-filtered-1"}),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::OK,
        "rate filtered-out issue: {s} {rate_body}"
    );
}
