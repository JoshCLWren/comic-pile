#![allow(clippy::unwrap_used, clippy::expect_used)]
//! HTTP regressions for v2 thread eligibility/explainEligibility (#5976).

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

static NEXT: AtomicUsize = AtomicUsize::new(1);
fn suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup(
    prefix: &str,
) -> (
    Arc<AppState>,
    String,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|k| match k {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    let username = format!("{prefix}-{}-{}", std::process::id(), suffix());
    let (token, csrf, user_id) = register(&state, &username).await;
    (state, token, csrf, user_id, guard)
}

async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    let response = router(state.clone()).oneshot(Request::builder().method("POST").uri("/api/v2/auth/register")
        .header("x-forwarded-for", format!("2001:db8::{:x}", NEXT.fetch_add(1, Ordering::Relaxed)))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"username":username,"email":format!("{username}@example.com"),"password":"correct-horse-battery"}).to_string())).unwrap()).await.unwrap();
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|c| c.to_str().ok())
        .find_map(|c| c.strip_prefix("csrf_token="))
        .and_then(|c| c.split(';').next())
        .unwrap()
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

async fn send(state: &Arc<AppState>, req: Request<Body>) -> (StatusCode, Value) {
    let resp = router(state.clone()).oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
fn get(uri: &str, token: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap()
}
fn post(uri: &str, token: &str, csrf: &str, body: Option<Value>) -> Request<Body> {
    let b = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if let Some(body) = body {
        b.header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        b.body(Body::empty()).unwrap()
    }
}
type Conn = deadpool_postgres::Object;
async fn thread(conn: &Conn, user_id: i32, title: &str) -> i32 {
    conn.query_one("INSERT INTO threads (title, issues_remaining, queue_position, status, user_id) VALUES ($1, 0, 1, 'active', $2) RETURNING id", &[&title, &user_id]).await.unwrap().get(0)
}
async fn issue(conn: &Conn, thread_id: i32, number: &str, position: i32, status: &str) -> i32 {
    conn.query_one("INSERT INTO issues (thread_id, issue_number, status, created_at, position) VALUES ($1, $2, $3, NOW(), $4) RETURNING id", &[&thread_id, &number, &status, &position]).await.unwrap().get(0)
}
async fn frontier(conn: &Conn, thread_id: i32, issue_id: i32) {
    conn.execute(
        "UPDATE threads SET next_unread_issue_id = $2 WHERE id = $1",
        &[&thread_id, &issue_id],
    )
    .await
    .unwrap();
}
async fn dependency(conn: &Conn, source: i32, target: i32, _position: Option<i32>) {
    conn.execute(
        "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin) VALUES (NOW(), $1, $2, 'reader')",
        &[&source, &target],
    )
    .await
    .unwrap();
}
async fn extra_user(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    register(
        state,
        &format!("{prefix}-{}-{}", std::process::id(), suffix()),
    )
    .await
}

#[tokio::test]
async fn v2_thread_eligibility_and_explain_eligibility_contract() {
    let (state, token, csrf, user_id, _guard) = setup("tord-v2-elig").await;
    let (_t2, _c2, user2) = extra_user(&state, "tord-v2-elig2").await;
    let conn = state.pool.get().await.unwrap();
    let (blocked, blocker) = (
        thread(&conn, user_id, "Blocked Series").await,
        thread(&conn, user_id, "Blocker Series").await,
    );
    let (bi, bri) = (
        issue(&conn, blocked, "5", 1, "unread").await,
        issue(&conn, blocker, "12", 1, "unread").await,
    );
    for (t, i) in [(blocked, bi), (blocker, bri)] {
        frontier(&conn, t, i).await;
    }
    dependency(&conn, bri, bi, None).await;
    let (a, b) = (
        thread(&conn, user_id, "Cycle A").await,
        thread(&conn, user_id, "Cycle B").await,
    );
    let (a1, a2, b1) = (
        issue(&conn, a, "1", 1, "unread").await,
        issue(&conn, a, "2", 2, "unread").await,
        issue(&conn, b, "1", 1, "unread").await,
    );
    frontier(&conn, a, a1).await;
    frontier(&conn, b, b1).await;
    dependency(&conn, a2, b1, None).await;
    dependency(&conn, b1, a1, None).await;
    let (foreign, missing) = (thread(&conn, user2, "Foreign Series").await, 9_999_999i32);

    let (s, body) = send(
        &state,
        get(
            &format!("/api/v2/threads/{blocked}/eligibility"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{body:?}");
    assert_eq!(body["is_blocked"], true);
    assert_eq!(
        body["blocking_reasons"],
        json!(["Reader prerequisite: waiting on Blocker Series #12"])
    );
    assert_eq!(body["blocking_dependencies"][0]["thread_id"], blocker);
    let (s, body) = send(
        &state,
        get(
            &format!("/api/v2/threads/{blocker}/eligibility"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(
        (s, &body),
        (
            StatusCode::OK,
            &json!({"is_blocked": false, "blocking_reasons": [], "blocking_dependencies": []})
        )
    );
    for id in [foreign, missing] {
        let (s, body) = send(
            &state,
            get(&format!("/api/v2/threads/{id}/eligibility"), &token, &csrf),
        )
        .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        assert_eq!(body["detail"], format!("Thread {id} not found"));
    }
    let response = router(state.clone())
        .oneshot(post(
            "/api/v2/threads:explainEligibility",
            &token,
            &csrf,
            Some(json!({"thread_ids":[blocked,foreign,a,blocker,blocked,missing]})),
        ))
        .await
        .unwrap();
    let s = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(s, StatusCode::OK, "{body:?}");
    let first = text.find(&format!("\"{blocked}\":")).unwrap();
    let foreign_pos = text.find(&format!("\"{foreign}\":")).unwrap();
    let a_pos = text.find(&format!("\"{a}\":")).unwrap();
    let blocker_pos = text.find(&format!("\"{blocker}\":")).unwrap();
    let missing_pos = text.find(&format!("\"{missing}\":")).unwrap();
    assert!(
        first < foreign_pos
            && foreign_pos < a_pos
            && a_pos < blocker_pos
            && blocker_pos < missing_pos,
        "request order must be preserved: {text}"
    );
    assert_eq!(body["threads"][blocked.to_string()]["is_blocked"], true);
    for id in [foreign, missing] {
        assert_eq!(
            body["threads"][id.to_string()],
            json!({"is_blocked": false, "blocking_reasons": ["Thread not found"], "blocking_dependencies": []})
        );
    }
    assert!(body["threads"][a.to_string()]["blocking_reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r
            .as_str()
            .unwrap_or("")
            .contains("Reading constraint cycle")));
    assert_eq!(body["threads"][a.to_string()]["is_blocked"], true);
    assert_eq!(body["threads"][blocker.to_string()]["is_blocked"], false);
}
