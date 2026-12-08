#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6290: Reading List create/update through the shared global CBL definition
//! layer.
//!
//! DB-backed HTTP tests proving that create and update on the v2 Reading List
//! surface write one shared definition plus the caller's participation, that
//! the authority's edit advances the definition revision, and that a reader
//! cannot overwrite another reader's definition.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

static NEXT_IP: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(700);

pub const PASSWORD: &str = "correct-horse-battery";

struct Reader {
    id: i32,
    token: String,
    csrf: String,
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value, Vec<String>) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let cookies: Vec<String> = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| {
            value
                .to_str()
                .ok()
                .map(|s| s.split(';').next().unwrap().to_owned())
        })
        .collect();
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body, cookies)
}

fn extract_csrf(cookies: &[String]) -> String {
    cookies
        .iter()
        .find_map(|cookie| {
            cookie
                .strip_prefix("csrf_token=")
                .map(|rest| rest.split(';').next().unwrap().to_owned())
        })
        .expect("csrf cookie in register response")
}

async fn register(state: &Arc<AppState>, label: &str) -> Reader {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let ip = NEXT_IP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (status, body, cookies) = send(
        state,
        Request::builder()
            .method("POST")
            .uri("/api/v2/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-forwarded-for", format!("198.51.102.{ip}"))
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
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let csrf = extract_csrf(&cookies);
    let conn = state.pool.get().await.unwrap();
    let id: i32 = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .unwrap()
        .get(0);
    Reader {
        id,
        token: body["access_token"].as_str().unwrap().to_owned(),
        csrf,
    }
}

async fn authed(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    reader: &Reader,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let (status, value, _) = send(
        state,
        builder
            .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
            .unwrap(),
    )
    .await;
    (status, value)
}

async fn setup() -> (Arc<AppState>, Reader, tokio::sync::MutexGuard<'static, ()>) {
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
    let reader = register(&state, "rcbl-reader").await;
    (state, reader, guard)
}

async fn seed_issues(state: &Arc<AppState>, user_id: i32) -> Vec<i32> {
    let conn = state.pool.get().await.unwrap();
    let thread_id = 82000 + user_id;
    conn.execute(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES ($1, $2, 'Test Series', 3, 1, 'active', '[]'::json, false, false, false, NOW())",
        &[&thread_id, &user_id],
    )
    .await
    .unwrap();
    let mut ids = Vec::new();
    for n in 1..=3 {
        let issue_id = 83000 + user_id * 10 + n;
        conn.execute(
            "INSERT INTO issues (id, thread_id, issue_number, position, status, read_at, created_at)
             VALUES ($1, $2, $3, $4, 'unread', NULL, NOW())",
            &[&issue_id, &thread_id, &format!("{n}"), &n],
        )
        .await
        .unwrap();
        ids.push(issue_id);
    }
    drop(conn);
    ids
}

#[tokio::test]
async fn create_reading_list_writes_one_shared_definition_and_adoption() {
    let (state, reader, _guard) = setup().await;
    let issue_ids = seed_issues(&state, reader.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &reader,
        Some(json!({
            "name": "Shared Definition List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE authority_user_id = $1",
            &[&reader.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(def_count, 1, "one shared definition per manual create");

    let adoption_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE user_id = $1 AND custom_cbl_list_id = $2",
            &[&reader.id, &list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoption_count, 1, "caller adopts the shared definition");

    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = (SELECT id FROM global_cbl_definitions WHERE authority_user_id = $1)",
            &[&reader.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        entry_count,
        issue_ids.len() as i64,
        "definition entries mirror the list"
    );
}

#[tokio::test]
async fn update_reading_list_edits_shared_definition_and_propagates() {
    let (state, reader, _guard) = setup().await;
    let issue_ids = seed_issues(&state, reader.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &reader,
        Some(json!({
            "name": "Editable List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let updated_at = body["updated_at"].as_str().unwrap().to_owned();
    let conn = state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "SELECT definition_id FROM global_cbl_definition_adoptions WHERE custom_cbl_list_id = $1 AND user_id = $2",
            &[&list_id, &reader.id],
        )
        .await
        .unwrap()
        .get(0);
    let revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);

    let (status, body) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &reader,
        Some(json!({
            "expected_updated_at": updated_at,
            "name": "Renamed List",
            "issue_ids": vec![issue_ids[0]],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "Renamed List", "{body}");

    let conn = state.pool.get().await.unwrap();
    let new_revision: String = conn
        .query_one(
            "SELECT updated_at::text FROM global_cbl_definitions WHERE id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_ne!(
        new_revision, revision,
        "edit must advance the definition revision"
    );
    let entry_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_entries WHERE definition_id = $1",
            &[&definition_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entry_count, 1, "definition now has one entry");
}

#[tokio::test]
async fn non_authority_cannot_overwrite_another_readers_definition() {
    let (state, authority, _guard) = setup().await;
    let issue_ids = seed_issues(&state, authority.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/reading-lists",
        &authority,
        Some(json!({
            "name": "Authority List",
            "issue_ids": issue_ids,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = body["id"].as_i64().unwrap() as i32;
    let updated_at = body["updated_at"].as_str().unwrap().to_owned();

    let outsider = register(&state, "rcbl-outsider").await;

    let (status, body) = authed(
        &state,
        "PUT",
        &format!("/api/v2/reading-lists/{list_id}"),
        &outsider,
        Some(json!({
            "expected_updated_at": updated_at,
            "name": "Hijacked",
            "issue_ids": issue_ids.clone(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, _) = authed(
        &state,
        "DELETE",
        &format!("/api/v2/reading-lists/{list_id}"),
        &outsider,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let conn = state.pool.get().await.unwrap();
    let def_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE authority_user_id = $1",
            &[&authority.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        def_count, 1,
        "outsider could not remove the authority's definition"
    );
}
