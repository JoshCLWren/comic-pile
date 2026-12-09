#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_IP: AtomicU16 = AtomicU16::new(250);

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, body, cookies)
}

fn cookie_value(cookies: &[String], name: &str) -> Option<String> {
    cookies.iter().find_map(|cookie| {
        cookie
            .strip_prefix(&format!("{name}="))
            .and_then(|rest| rest.split(';').next())
            .map(str::to_owned)
    })
}

async fn register_and_login(state: &Arc<AppState>, username: &str) -> (String, String) {
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let (status, registered, cookies) = send(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", format!("198.51.100.{ip}"))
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
    .await;
    assert_eq!(status, StatusCode::OK, "{registered}");
    let csrf = cookie_value(&cookies, "csrf_token").expect("csrf cookie");
    let token = registered["access_token"]
        .as_str()
        .expect("access token")
        .to_string();
    (token, csrf)
}

async fn authed_json(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .unwrap();
    let (status, value, _) = send(state, request).await;
    (status, value)
}

async fn dependency_rows(state: &Arc<AppState>) -> Vec<(i32, i32, i32, Option<String>)> {
    let conn = db::checkout(state).await.expect("conn");
    conn.query(
        "SELECT id, source_issue_id, target_issue_id, note
         FROM dependencies ORDER BY id",
        &[],
    )
    .await
    .expect("dependency rows")
    .iter()
    .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
    .collect()
}

async fn eligible_ids(state: &Arc<AppState>, token: &str, csrf: &str) -> Vec<i32> {
    let (status, body) = authed_json(
        state,
        "GET",
        "/api/v2/roll/eligible-issue-ids",
        token,
        csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["issue_ids"]
        .as_array()
        .expect("eligible issue_ids array")
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect()
}

#[tokio::test]
async fn plan_save_edit_delete_leaves_dependencies_unchanged_6508() {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-6508").await;
    let user_id = {
        let conn = db::checkout(&state).await.unwrap();
        let row = conn
            .query_one("SELECT id FROM users WHERE username = $1", &[&"cp-6508"])
            .await
            .unwrap();
        row.get::<_, i32>(0)
    };

    // Four single-issue threads: two hosts for a reader-authored prerequisite
    // and two for a plan checkpoint that the pre-#6508 writer would have
    // compiled into a canonical dependency edge.
    let conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(&format!(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status)
         VALUES (965081, {user_id}, 'T1', 1, 1, 'active'),
                (965082, {user_id}, 'T2', 1, 2, 'active'),
                (965083, {user_id}, 'T3', 1, 3, 'active'),
                (965084, {user_id}, 'T4', 1, 4, 'active');
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (9650811, 965081, '1', 'unread', NOW(), 1),
                (9650821, 965082, '1', 'unread', NOW(), 1),
                (9650831, 965083, '1', 'unread', NOW(), 1),
                (9650841, 965084, '1', 'unread', NOW(), 1);"
    ))
    .await
    .unwrap();
    drop(conn);

    // Without a reader prerequisite every thread frontier is eligible.
    let eligible = eligible_ids(&state, &token, &csrf).await;
    assert!(
        eligible.contains(&9650821),
        "the dependency target starts eligible: {eligible:?}"
    );

    // A reader-authored prerequisite through the canonical API must keep
    // blocking its target exactly as before this change.
    let (status, created_dep) = authed_json(
        &state,
        "POST",
        "/api/v2/dependencies/",
        &token,
        &csrf,
        Some(json!({
            "source_type": "issue",
            "source_id": 9650811,
            "target_type": "issue",
            "target_id": 9650821
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created_dep}");
    let eligible = eligible_ids(&state, &token, &csrf).await;
    assert!(
        eligible.contains(&9650811),
        "the prerequisite source stays eligible: {eligible:?}"
    );
    assert!(
        !eligible.contains(&9650821),
        "the reader prerequisite must block its target: {eligible:?}"
    );

    // Snapshot every dependency row (id, endpoints and note) so an insert,
    // upsert or retire cannot hide behind a COUNT(*) that stays equal.
    let before = dependency_rows(&state).await;
    assert_eq!(before.len(), 1, "only the reader prerequisite exists");

    let plan_body = |name: &str| {
        json!({
            "name": name,
            "ordering_mode": "informational",
            "lanes": [{"id": "main", "name": "Main", "order": 0}],
            "nodes": [
                {"id": "n0", "node_type": "issue", "ref_id": 9650831, "lane_id": "main", "position": 0},
                {
                    "id": "n1",
                    "node_type": "issue",
                    "ref_id": 9650841,
                    "lane_id": "main",
                    "position": 1,
                    "is_checkpoint": true,
                    "checkpoint_target_ref_id": 9650831
                }
            ]
        })
    };
    let (status, created) = authed_json(
        &state,
        "POST",
        "/api/v2/continuity-plans/",
        &token,
        &csrf,
        Some(plan_body("P")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let plan_id = created["id"].as_i64().unwrap();

    assert_eq!(
        dependency_rows(&state).await,
        before,
        "plan create must not insert or upsert a canonical dependency edge"
    );
    let eligible = eligible_ids(&state, &token, &csrf).await;
    assert!(
        !eligible.contains(&9650821),
        "plan create must not unblock the reader prerequisite target: {eligible:?}"
    );

    // edit
    let mut update = plan_body("P2");
    update["expected_updated_at"] = created["updated_at"].clone();
    let (status, updated) = authed_json(
        &state,
        "PUT",
        &format!("/api/v2/continuity-plans/{plan_id}"),
        &token,
        &csrf,
        Some(update),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");

    assert_eq!(
        dependency_rows(&state).await,
        before,
        "plan edit must not insert, upsert or retire a canonical dependency edge"
    );
    let eligible = eligible_ids(&state, &token, &csrf).await;
    assert!(
        !eligible.contains(&9650821),
        "plan edit must not unblock the reader prerequisite target: {eligible:?}"
    );

    // delete
    let (status, _) = authed_json(
        &state,
        "DELETE",
        &format!("/api/v2/continuity-plans/{plan_id}"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    assert_eq!(
        dependency_rows(&state).await,
        before,
        "plan delete must not retire dependency edges"
    );
    let eligible = eligible_ids(&state, &token, &csrf).await;
    assert!(
        !eligible.contains(&9650821),
        "plan delete must not unblock the reader prerequisite target: {eligible:?}"
    );
}
