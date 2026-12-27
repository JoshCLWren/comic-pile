#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Database-backed regressions for every tag mutation through the mounted router.

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::Value;
use std::sync::Arc;

// Distinct proxied clients for registration: the production limiter is
// intentionally process-global even when each test resets PostgreSQL.
use tower::ServiceExt;

async fn setup() -> (
    Arc<AppState>,
    String,
    i32,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-tags-secret".into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let _guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let username = format!("tag-user-{}-{}", std::process::id(), unique_suffix());
    let (token, _csrf, user_id) =
        comicpile_roll_service::test_support::seeded_user::seed_user(&state, &username).await;

    state.pool.get().await.unwrap().execute(
        "INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id) VALUES (1, 'Tag thread', 1, 1, 'active', $1)", &[&user_id],
    ).await.unwrap();
    let created = mutation(
        &state,
        &token,
        "POST",
        "/api/v2/tags",
        serde_json::json!({"name":"Original","color":"red"}),
    )
    .await;
    assert_eq!(created.0, StatusCode::OK, "{created:?}");
    (
        state,
        token,
        created.1["tag"]["id"].as_i64().unwrap() as i32,
        _guard,
    )
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 16 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn mutation(
    state: &Arc<AppState>,
    token: &str,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("cookie", "csrf_token=synthetic-tags-csrf")
            .header("x-csrf-token", "synthetic-tags-csrf")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

async fn read(state: &Arc<AppState>, token: &str, path: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

async fn assignment_count(state: &Arc<AppState>, tag_id: i32) -> i64 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT COUNT(*)::bigint FROM tag_assignments_arc WHERE tag_id = $1",
            &[&tag_id],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn create_tag_writes_database_row() {
    let (state, token, _tag_id, _guard) = setup().await;
    let result = mutation(
        &state,
        &token,
        "POST",
        "/api/v2/tags",
        serde_json::json!({"name":"Additional","color":"red"}),
    )
    .await;
    assert_eq!(result.0, StatusCode::OK, "{result:?}");
    let tag_id = result.1["tag"]["id"].as_i64().unwrap() as i32;
    let name: String = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT name FROM tags WHERE id = $1", &[&tag_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(name, "Additional");
}

#[tokio::test]
async fn update_tag_persists_name_and_color() {
    let (state, token, tag_id, _guard) = setup().await;
    let result = mutation(
        &state,
        &token,
        "PATCH",
        &format!("/api/v2/tags/{tag_id}"),
        serde_json::json!({"name":"Renamed","color":"blue"}),
    )
    .await;
    assert_eq!(result.0, StatusCode::OK, "{result:?}");
    assert_eq!(result.1["name"], "Renamed");
    let name: String = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT name FROM tags WHERE id = $1", &[&tag_id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(name, "Renamed");
}

#[tokio::test]
async fn assign_tag_inserts_assignment() {
    let (state, token, tag_id, _guard) = setup().await;
    let result = mutation(
        &state,
        &token,
        "POST",
        &format!("/api/v2/tags/{tag_id}/assignments"),
        serde_json::json!({"target_type":"Thread","target_id":1}),
    )
    .await;
    assert_eq!(result.0, StatusCode::OK, "{result:?}");
    assert_eq!(assignment_count(&state, tag_id).await, 1);
}

#[tokio::test]
async fn unassign_tag_removes_assignment() {
    let (state, token, tag_id, _guard) = setup().await;
    assert_eq!(
        mutation(
            &state,
            &token,
            "POST",
            &format!("/api/v2/tags/{tag_id}/assignments"),
            serde_json::json!({"target_type":"Thread","target_id":1})
        )
        .await
        .0,
        StatusCode::OK
    );
    let result = mutation(
        &state,
        &token,
        "DELETE",
        &format!("/api/v2/tags/{tag_id}/assignments/Thread/1"),
        serde_json::json!({"target_type":"Thread","target_id":1}),
    )
    .await;
    assert_eq!(result.0, StatusCode::OK, "{result:?}");
    assert_eq!(assignment_count(&state, tag_id).await, 0);
}

#[tokio::test]
async fn unassign_tag_rejects_unsupported_target_type_with_400() {
    let (state, token, tag_id, _guard) = setup().await;
    assert_eq!(
        mutation(
            &state,
            &token,
            "POST",
            &format!("/api/v2/tags/{tag_id}/assignments"),
            serde_json::json!({"target_type":"Thread","target_id":1})
        )
        .await
        .0,
        StatusCode::OK
    );
    let result = mutation(
        &state,
        &token,
        "DELETE",
        &format!("/api/v2/tags/{tag_id}/assignments/Bogus/1"),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(result.0, StatusCode::BAD_REQUEST, "{result:?}");
    assert!(
        result.1["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("Unsupported target type 'Bogus'"),
        "{result:?}"
    );
    assert_eq!(assignment_count(&state, tag_id).await, 1);
}

#[tokio::test]
async fn bulk_assign_tag_writes_unique_assignments() {
    let (state, token, tag_id, _guard) = setup().await;
    let result = mutation(
        &state,
        &token,
        "POST",
        &format!("/api/v2/tags/{tag_id}/assignment-batches"),
        serde_json::json!({"target_type":"Thread","target_ids":[1,1]}),
    )
    .await;
    assert_eq!(result.0, StatusCode::OK, "{result:?}");
    assert_eq!(result.1["affected_ids"], serde_json::json!([1]));
    assert_eq!(assignment_count(&state, tag_id).await, 1);
}

#[tokio::test]
async fn bulk_unassign_tag_removes_assignments() {
    let (state, token, tag_id, _guard) = setup().await;
    assert_eq!(
        mutation(
            &state,
            &token,
            "POST",
            &format!("/api/v2/tags/{tag_id}/assignments"),
            serde_json::json!({"target_type":"Thread","target_id":1})
        )
        .await
        .0,
        StatusCode::OK
    );
    let result = mutation(
        &state,
        &token,
        "POST",
        &format!("/api/v2/tags/{tag_id}/unassignment-batches"),
        serde_json::json!({"target_type":"Thread","target_ids":[1]}),
    )
    .await;
    assert_eq!(result.0, StatusCode::OK, "{result:?}");
    assert_eq!(assignment_count(&state, tag_id).await, 0);
}

#[tokio::test]
async fn delete_tag_cascades_assignments() {
    let (state, token, tag_id, _guard) = setup().await;
    let assigned = mutation(
        &state,
        &token,
        "POST",
        &format!("/api/v2/tags/{tag_id}/assignments"),
        serde_json::json!({"target_type":"Thread","target_id":1}),
    )
    .await;
    assert_eq!(assigned.0, StatusCode::OK, "{assigned:?}");
    assert_eq!(assignment_count(&state, tag_id).await, 1);
    let result = mutation(
        &state,
        &token,
        "DELETE",
        &format!("/api/v2/tags/{tag_id}"),
        serde_json::json!({}),
    )
    .await;
    assert_eq!(result.0, StatusCode::OK, "{result:?}");
    let remaining: i64 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT COUNT(*)::bigint FROM tags WHERE id = $1",
            &[&tag_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(remaining, 0);
    assert_eq!(assignment_count(&state, tag_id).await, 0);
}

/// The tag metadata view counts effective comics (direct, thread and reading
/// list paths), lists them with saved ratings, and aggregates the rating spread.
#[tokio::test]
async fn tag_insights_lists_effective_comics_and_rating_spread() {
    let (state, token, tag_id, _guard) = setup().await;
    let client = state.pool.get().await.unwrap();
    let user_id: i32 = client
        .query_one("SELECT user_id FROM threads WHERE id = 1", &[])
        .await
        .unwrap()
        .get(0);
    client
        .batch_execute(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position, read_at)
             VALUES (101, 1, '1', 'read', now(), 1, now()),
                    (102, 1, '2', 'read', now(), 2, now()),
                    (103, 1, '3', 'unread', now(), 3, NULL)",
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO events (user_id, type, timestamp, issue_id, rating)
             VALUES ($1, 'rate', now() - interval '1 day', 101, 2.0),
                    ($1, 'rate', now(), 101, 5.0),
                    ($1, 'rate', now(), 102, 3.0)",
            &[&user_id],
        )
        .await
        .unwrap();
    drop(client);

    for (target_type, target_id) in [("Issue", 101), ("Thread", 1)] {
        let assigned = mutation(
            &state,
            &token,
            "POST",
            &format!("/api/v2/tags/{tag_id}/assignments"),
            serde_json::json!({"target_type": target_type, "target_id": target_id}),
        )
        .await;
        assert_eq!(assigned.0, StatusCode::OK, "{assigned:?}");
    }

    let (status, first) = read(
        &state,
        &token,
        &format!("/api/v2/tags/{tag_id}/insights?limit=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    assert_eq!(first["comic_count"], 3);
    assert_eq!(first["read_comics"], 2);
    assert_eq!(first["unread_comics"], 1);
    assert_eq!(first["total_assignments"], 2);
    assert_eq!(
        first["assignments_by_target_type"],
        serde_json::json!({"Issue": 1, "Thread": 1})
    );
    assert_eq!(first["ratings"]["rated_comics"], 2);
    assert_eq!(first["ratings"]["average"], 4.0);
    assert_eq!(first["ratings"]["median"], 4.0);
    assert_eq!(first["ratings"]["minimum"], 3.0);
    assert_eq!(first["ratings"]["maximum"], 5.0);
    assert_eq!(first["comics"].as_array().unwrap().len(), 2);
    assert_eq!(first["has_more"], true);
    assert!(first.get("offset").is_none(), "{first:?}");
    let next = first["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_string();
    let direct = first["comics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|comic| comic["issue_id"] == 101)
        .unwrap();
    assert_eq!(direct["rating"], 5.0);
    assert_eq!(
        direct["sources"],
        serde_json::json!(["Issue", "Thread"]),
        "both direct and inherited paths are reported"
    );

    let (status, second) = read(
        &state,
        &token,
        &format!("/api/v2/tags/{tag_id}/insights?limit=2&cursor={next}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second:?}");
    assert_eq!(second["comics"].as_array().unwrap().len(), 1);
    assert_eq!(second["has_more"], false);
    assert_eq!(second["comics"][0]["issue_id"], 103);
    assert_eq!(second["next_cursor"], serde_json::Value::Null);
    let first_ids: Vec<_> = first["comics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|comic| comic["issue_id"].clone())
        .collect();
    assert!(
        !first_ids.contains(&second["comics"][0]["issue_id"]),
        "pages must not repeat a comic"
    );

    let (status, bad) = read(
        &state,
        &token,
        &format!("/api/v2/tags/{tag_id}/insights?cursor=not-a-cursor"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad:?}");

    let (status, invalid) = read(
        &state,
        &token,
        &format!("/api/v2/tags/{tag_id}/insights?limit=201"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{invalid:?}");
    assert!(
        invalid["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("limit must be between 1 and 200"),
        "{invalid:?}"
    );
}

/// A private tag owned by another reader is indistinguishable from a missing one.
#[tokio::test]
async fn tag_insights_hides_another_readers_private_tag() {
    let (state, token, _tag_id, _guard) = setup().await;
    let client = state.pool.get().await.unwrap();
    let other_id: i32 = client
        .query_one(
            "INSERT INTO users (username) VALUES ('other-reader') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let hidden: i32 = client
        .query_one(
            "INSERT INTO tags (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES ('Hidden', 'hidden', 'private', $1, '#DC2626', now(), now()) RETURNING id",
            &[&other_id],
        )
        .await
        .unwrap()
        .get(0);
    drop(client);

    let (status, body) = read(&state, &token, &format!("/api/v2/tags/{hidden}/insights")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body:?}");
    assert_eq!(body["detail"], format!("Tag {hidden} does not exist"));
}
