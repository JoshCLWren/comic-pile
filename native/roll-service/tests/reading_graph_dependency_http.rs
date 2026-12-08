#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Owner-scoped dependency and Reading Graph repair regressions.
//!
//! Split from `reading_cycle_containment` so that file stays within its size
//! ratchet while still exercising the mounted Rust `/api/v2` handlers against
//! the canonical disposable Postgres schema.

mod incident_fixtures;
use incident_fixtures as fixture;

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use tower::ServiceExt;

const PASSWORD: &str = "correct-horse-battery";

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ))
}

async fn database() -> Option<(Arc<AppState>, tokio::sync::MutexGuard<'static, ()>)> {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    Some((state, guard))
}

async fn register(state: &Arc<AppState>, username: &str) -> (String, String, i32) {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT_IP: AtomicU16 = AtomicU16::new(1);
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", format!("198.51.100.{ip}"))
                .body(Body::from(
                    json!({
                        "username": username,
                        "email": format!("{username}@example.com"),
                        "password": PASSWORD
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
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    let token = value["access_token"].as_str().unwrap().to_string();
    let id = user_id(state, username).await;
    (token, csrf, id)
}

async fn user_id(state: &Arc<AppState>, username: &str) -> i32 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one("SELECT id FROM users WHERE username=$1", &[&username])
        .await
        .unwrap()
        .get(0)
}

async fn send(
    state: &Arc<AppState>,
    auth: (&str, &str),
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let (token, csrf) = auth;
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let response = router(state.clone())
        .oneshot(
            builder
                .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

async fn insert_thread(state: &Arc<AppState>, owner: i32, title: &str, queue: i32) -> i32 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "INSERT INTO threads
           (title, issues_remaining, queue_position, status, user_id, created_at)
         VALUES ($1,0,$2,'active',$3,NOW())
         RETURNING id",
        &[&title, &queue, &owner],
    )
    .await
    .unwrap()
    .get(0)
}

/// Insert a thread with an explicit persisted order and return `label -> id`.
async fn seed_thread(
    state: &Arc<AppState>,
    owner: i32,
    title: &str,
    queue: i32,
    labels: &[&str],
) -> (i32, BTreeMap<String, i32>) {
    let thread = insert_thread(state, owner, title, queue).await;
    let conn = state.pool.get().await.unwrap();
    let mut ids = BTreeMap::new();
    for (position, label) in labels.iter().enumerate() {
        let id: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
                 VALUES ($1,$2,'unread',NOW(),$3) RETURNING id",
                &[&thread, label, &(position as i32 + 1)],
            )
            .await
            .unwrap()
            .get(0);
        ids.insert((*label).to_string(), id);
    }
    (thread, ids)
}

async fn seed_list(
    state: &Arc<AppState>,
    owner: i32,
    name: &str,
    mode: &str,
    issue_ids: &[i32],
) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at)
             VALUES ($1,$2,$3,NOW(),NOW()) RETURNING id",
            &[&owner, &name, &mode],
        )
        .await
        .unwrap()
        .get(0);
    for (position, issue_id) in issue_ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
             VALUES ($1,$2,$3,NOW())",
            &[&list_id, issue_id, &(position as i32)],
        )
        .await
        .unwrap();
    }
    list_id
}

#[tokio::test]
async fn dependency_lifecycle_validation_and_owner_scoped_delete() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "dependency-lifecycle-owner").await;
    let auth = (token.as_str(), csrf.as_str());
    let (other_token, other_csrf, _other) = register(&state, "dependency-lifecycle-other").await;
    let other_auth = (other_token.as_str(), other_csrf.as_str());

    let (_a, a_ids) = seed_thread(&state, owner, "Alpha", 1, &["1", "2"]).await;
    let (_b, b_ids) = seed_thread(&state, owner, "Beta", 2, &["1", "2"]).await;

    // Thread-level and mixed requests keep the Python rejection semantics.
    let (status, body) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "thread",
            "source_id": 1,
            "target_type": "thread",
            "target_id": 2
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["detail"]
        .as_str()
        .unwrap()
        .contains("no longer supported"));

    let (status, body) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue",
            "source_id": a_ids["1"],
            "target_type": "issue",
            "target_id": a_ids["1"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, created) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue",
            "source_id": a_ids["1"],
            "target_type": "issue",
            "target_id": b_ids["1"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let dependency_id = created["id"].as_i64().unwrap() as i32;

    // Duplicate edges are refused without a second row.
    let (status, body) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue",
            "source_id": a_ids["1"],
            "target_type": "issue",
            "target_id": b_ids["1"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["detail"], "Dependency already exists");

    // Another owner's delete sees the same 404 as a missing edge.
    let (status, body) = send(
        &state,
        other_auth,
        "DELETE",
        &format!("/api/v2/dependencies/{dependency_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, body) = send(
        &state,
        auth,
        "DELETE",
        &format!("/api/v2/dependencies/{dependency_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["message"], "Dependency deleted");

    let (status, body) = send(
        &state,
        auth,
        "DELETE",
        &format!("/api/v2/dependencies/{dependency_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn reading_graph_repair_confirm_is_idempotent_after_success() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "repair-idempotent").await;
    let auth = (token.as_str(), csrf.as_str());
    let (other_token, other_csrf, _other) = register(&state, "repair-idempotent-other").await;
    let other_auth = (other_token.as_str(), other_csrf.as_str());

    let (_thread, ids) =
        seed_thread(&state, owner, "B.P.R.D.: Hell on Earth", 1, &["130", "142"]).await;
    let list = seed_list(&state, owner, "Julix", "strict", &[ids["142"], ids["130"]]).await;
    let (_unrelated, unrelated_ids) = seed_thread(
        &state,
        owner,
        fixture::UNRELATED_FIXTURE_THREAD,
        2,
        &[fixture::UNRELATED_FIXTURE_ISSUE_NO],
    )
    .await;

    let (status, graph) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], "cycle");

    let repair = json!({
        "action": "delete_list",
        "list_id": list,
        "confirm": true
    });
    let (status, applied) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(repair.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["status_after"], "ok");

    // Retrying the same confirm after the constraint was already removed must be
    // safe and idempotent: no 500, no corruption, graph remains healthy.
    let (status, retried) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(repair),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{retried}");
    assert_eq!(retried["status_after"], "ok");
    assert_eq!(retried["applied"], false);
    assert_eq!(retried["removed"], "Constraint already removed");

    // The original receipt is owner-scoped: it must not make the same absent
    // identifier look successfully repaired to another reader.
    let (status, foreign_retry) = send(
        &state,
        other_auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(json!({"action": "delete_list", "list_id": list, "confirm": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_retry}");

    let (status, graph_after) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, StatusCode::OK, "{graph_after}");
    assert_eq!(graph_after["status"], "ok");

    let (status, eligible) =
        send(&state, auth, "GET", "/api/v2/roll/eligible-issue-ids", None).await;
    assert_eq!(status, StatusCode::OK, "{eligible}");
    let eligible_ids: Vec<i32> = eligible["issue_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert!(eligible_ids.contains(&unrelated_ids["1"]));

    let conn = state.pool.get().await.unwrap();
    let list_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_lists WHERE id=$1",
            &[&list],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        list_count, 0,
        "repair must not re-create or duplicate the deleted list"
    );
    let receipt_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM events
             WHERE user_id=$1 AND type='reading_graph_repair'
               AND context::jsonb @> $2::text::jsonb",
            &[
                &owner,
                &json!({"action": "delete_list", "list_id": list}).to_string(),
            ],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(receipt_count, 1, "retry must not write another receipt");
}
