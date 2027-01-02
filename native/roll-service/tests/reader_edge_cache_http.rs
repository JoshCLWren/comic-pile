#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Per-reader edge caching over the deployed router (#8408): which reads the
//! edge may store, under which tag and key, and that everything else stays
//! fail-closed. Requires `RUST_ROLL_TEST_DATABASE_URL`.

use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderMap, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const READER: &str = "x-comicpile-reader";
const CDN: &str = "vercel-cdn-cache-control";
const TAG: &str = "vercel-cache-tag";

struct Reader {
    token: String,
    csrf: String,
    id: i32,
}

async fn reader(state: &Arc<AppState>, prefix: &str) -> Reader {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{prefix}-{}-{suffix}", std::process::id());
    let (token, csrf, id) = test_support::seeded_user::seed_user(state, &username).await;
    Reader { token, csrf, id }
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, HeaderMap, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, body)
}

fn edge_get(path: &str, token: &str) -> Request<Body> {
    Request::get(path)
        .header(READER, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

fn write(method: &str, path: &str, reader: &Reader, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", reader.token))
        .header("x-csrf-token", &reader.csrf)
        .header(header::COOKIE, format!("csrf_token={}", reader.csrf))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn assert_not_storable(headers: &HeaderMap, context: &str) {
    assert!(headers.get(CDN).is_none(), "{context}: {headers:?}");
    assert!(headers.get(TAG).is_none(), "{context}: {headers:?}");
}

/// One thread with one issue plus one reading list, so every parameterized
/// allowlisted read has a real row to answer for.
async fn seed_library(state: &Arc<AppState>, reader: &Reader, title: &str) -> (i32, i32) {
    let connection = state.pool.get().await.unwrap();
    let thread: i32 = connection
        .query_one(
            "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position,
                                  status, is_test, is_blocked,
                                  queue_position_is_manual, created_at)
             VALUES ($1, $2, 'Comic', 1, 1, 'active', false, false, false, NOW())
             RETURNING id",
            &[&reader.id, &title],
        )
        .await
        .unwrap()
        .get(0);
    let issue: i32 = connection
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
             VALUES ($1, '1', 1, 'unread', NOW()) RETURNING id",
            &[&thread],
        )
        .await
        .unwrap()
        .get(0);
    drop(connection);
    let (status, _, list) = send(
        state,
        write("POST", "/api/v2/reading-lists", reader, json!({"name": title, "issue_ids": [issue]})),
    )
    .await;
    assert!(status.is_success(), "{status} {list}");
    (i32::try_from(list["id"].as_i64().unwrap()).unwrap(), issue)
}

#[tokio::test]
async fn allowlisted_reads_are_stored_per_credential_under_a_reader_tag() {
    let state = test_support::test_state_with_register_budget(2)
        .await
        .expect("test state");
    let _guard = test_support::reset_for_test(&state).await;
    let alice = reader(&state, "edge-alice").await;
    let bob = reader(&state, "edge-bob").await;
    let (alice_list, alice_issue) = seed_library(&state, &alice, "Alice Only Comics").await;
    seed_library(&state, &bob, "Bob Only Comics").await;

    let list_reader = format!("/api/v2/reading-lists/{alice_list}/reader");
    let issue_comicvine = format!("/api/v2/issues/{alice_issue}/comicvine");
    for (path, area) in [
        ("/api/v2/threads", "library"),
        ("/api/v2/reading-lists", "library"),
        (list_reader.as_str(), "library"),
        ("/api/v2/reading-graph", "library"),
        ("/api/v2/readerManifest", "library"),
        ("/api/v2/creators", "creators"),
        (issue_comicvine.as_str(), "comicvine"),
        ("/api/v2/roll/die-state", "roll"),
        ("/api/v2/roll/eligible-issue-ids", "roll"),
    ] {
        let (status, headers, body) = send(&state, edge_get(path, &alice.token)).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert_eq!(headers[CDN], "max-age=60", "{path}");
        assert_eq!(headers[TAG], format!("u{}-{area}", alice.id), "{path}");
        let vary: Vec<_> = headers
            .get_all(header::VARY)
            .iter()
            .map(|value| value.to_str().unwrap())
            .collect();
        assert_eq!(vary, [READER], "{path}");
        assert!(
            headers[header::CACHE_CONTROL]
                .to_str()
                .unwrap()
                .starts_with("private"),
            "{path}: the browser copy stays private"
        );

        // A conditional read revalidates without offering the edge a new copy.
        let mut conditional = edge_get(path, &alice.token);
        conditional.headers_mut().insert(
            header::IF_NONE_MATCH,
            headers[header::ETAG].clone(),
        );
        let (status, headers, _) = send(&state, conditional).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "{path}");
        assert_eq!(headers[header::VARY], READER, "{path}");
        assert_not_storable(&headers, path);

        // The web client's own Authorization path is unchanged.
        let direct = Request::get(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", alice.token))
            .body(Body::empty())
            .unwrap();
        let (status, headers, _) = send(&state, direct).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_not_storable(&headers, path);
    }

    let (_, headers, body) = send(&state, edge_get("/api/v2/threads", &bob.token)).await;
    assert_eq!(headers[TAG], format!("u{}-library", bob.id));
    assert!(body.to_string().contains("Bob Only Comics"), "{body}");
    assert!(!body.to_string().contains("Alice Only Comics"), "{body}");

    // Another reader's row is a plain miss, never a stored answer.
    let (status, headers, _) = send(&state, edge_get(&list_reader, &bob.token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_not_storable(&headers, "another reader's list");
}

#[tokio::test]
async fn refused_credentials_and_unlisted_routes_stay_unstored() {
    let state = test_support::test_state_with_register_budget(2)
        .await
        .expect("test state");
    let _guard = test_support::reset_for_test(&state).await;
    let alice = reader(&state, "edge-refused").await;

    let missing = Request::get("/api/v2/threads").body(Body::empty()).unwrap();
    for (context, request) in [
        ("missing", missing),
        ("wrong", edge_get("/api/v2/threads", "not-a-token")),
        ("wrong", edge_get("/api/v2/creators", "not-a-token")),
    ] {
        let (status, headers, _) = send(&state, request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{context}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store", "{context}");
        assert_not_storable(&headers, context);
    }

    // The dedicated header is not a credential anywhere else, writes included.
    for path in ["/api/v2/auth/me", "/api/v2/threads/1"] {
        let (status, headers, _) = send(&state, edge_get(path, &alice.token)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        assert_not_storable(&headers, path);
    }
    let mut post = edge_get("/api/v2/reading-lists", &alice.token);
    *post.method_mut() = axum::http::Method::POST;
    let (status, headers, _) = send(&state, post).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_not_storable(&headers, "write");

    let (status, _, body) = send(
        &state,
        write("POST", "/api/v2/auth/logout", &alice, json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for path in ["/api/v2/threads", "/api/v2/readerManifest"] {
        let (status, headers, _) = send(&state, edge_get(path, &alice.token)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "revoked {path}");
        assert_not_storable(&headers, path);
    }
}
