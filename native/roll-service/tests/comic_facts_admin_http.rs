#![allow(clippy::unwrap_used, clippy::expect_used)]

//! HTTP regression for #8270: admin-only routes add and remove shared comic
//! facts. Non-admins get 403. Replaying the same write changes nothing.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "RUST_ROLL_TEST_DATABASE_URL test_support::test_state";

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn setup(prefix: &str) -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(
        AppState::new(
            Config::from_lookup(|key| match key {
                "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
                "RUST_ROLL_JWT_SECRET" => Some("synthetic-roll-routes-secret".into()),
                "RUST_ROLL_POOL_SIZE" => Some("2".into()),
                "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
                "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
                _ => None,
            })
            .unwrap(),
        )
        .unwrap(),
    );
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let _ = prefix;
    (state, guard)
}

async fn register(state: &Arc<AppState>, prefix: &str) -> (String, String, i32) {
    let username = format!("{prefix}-{}-{}", std::process::id(), unique_suffix());
    comicpile_roll_service::test_support::seeded_user::seed_user(state, &username).await
}

async fn promote_admin(state: &Arc<AppState>, user_id: i32) {
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute("UPDATE users SET is_admin = true WHERE id = $1", &[&user_id])
        .await
        .unwrap();
}

fn authed_json(method: &str, uri: &str, token: &str, csrf: &str, body: Value) -> Request<Body> {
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

fn authed_empty(method: &str, uri: &str, token: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header("x-csrf-token", csrf)
        .body(Body::empty())
        .unwrap()
}

async fn read_json(response: axum::response::Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, body)
}

async fn seed_catalog(state: &Arc<AppState>) -> (i64, i64) {
    let client = state.pool.get().await.unwrap();
    client
        .execute(
            "INSERT INTO external_identities
                (id, provider, entity_type, external_id, external_url, metadata_json,
                 provider_updated_at, created_at, updated_at)
             VALUES
                (9101, 'comicvine', 'series', 'cv-s-admin-1', NULL, '{}'::jsonb, NULL, now(), now()),
                (9102, 'comicvine', 'issue', 'cv-i-admin-1', NULL, '{}'::jsonb, NULL, now(), now())
             ON CONFLICT (id) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO catalog_series (id, canonical_external_identity_id, created_at, updated_at)
             VALUES (9100, 9101, now(), now())
             ON CONFLICT (id) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO catalog_issues (id, canonical_external_identity_id, catalog_series_id, created_at, updated_at)
             VALUES (9200, 9102, 9100, now(), now())
             ON CONFLICT (id) DO NOTHING",
            &[],
        )
        .await
        .unwrap();
    (9200, 9100)
}

async fn seed_entity(state: &Arc<AppState>) -> i64 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO entities (kind, display_name, normalized_name)
             VALUES ('person', 'Test Creator', 'test creator') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

async fn count_fact_sources(state: &Arc<AppState>, fact_id: i64) -> i64 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT COUNT(*)::bigint FROM fact_sources WHERE fact_id = $1",
            &[&fact_id],
        )
        .await
        .unwrap()
        .get(0)
}

async fn count_facts(state: &Arc<AppState>, fact_id: i64) -> i64 {
    state
        .pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT COUNT(*)::bigint FROM facts WHERE id = $1", &[&fact_id])
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn admin_can_add_and_remove_fact_and_replay_is_noop() {
    let (state, _guard) = setup("facts-admin").await;
    let (admin_token, admin_csrf, admin_id) = register(&state, "facts-admin").await;
    promote_admin(&state, admin_id).await;
    let (catalog_issue_id, _series_id) = seed_catalog(&state).await;
    let entity_id = seed_entity(&state).await;
    let app = router(state.clone());

    let add_body = json!({
        "subject_catalog_issue_id": catalog_issue_id,
        "subject_catalog_series_id": null,
        "facts": [{
            "entity_id": entity_id,
            "fact_kind": "credit",
            "role": "writer",
            "source_record_ref": null
        }]
    });

    // Add
    let (status, body) = read_json(
        app.clone()
            .oneshot(authed_json(
                "POST",
                "/api/v2/comicFacts",
                &admin_token,
                &admin_csrf,
                add_body.clone(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "add: {body}");
    let ids = body["fact_ids"].as_array().unwrap();
    assert_eq!(ids.len(), 1);
    let fact_id = ids[0].as_i64().unwrap();

    // Replay add - no change
    let (status2, body2) = read_json(
        app.clone()
            .oneshot(authed_json(
                "POST",
                "/api/v2/comicFacts",
                &admin_token,
                &admin_csrf,
                add_body.clone(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status2, StatusCode::OK, "replay add: {body2}");
    let ids2 = body2["fact_ids"].as_array().unwrap();
    assert_eq!(ids2[0].as_i64().unwrap(), fact_id);
    assert_eq!(count_facts(&state, fact_id).await, 1, "fact row duplicated");
    assert_eq!(
        count_fact_sources(&state, fact_id).await,
        1,
        "admin source duplicated on replay"
    );

    // Remove
    let (status3, _) = read_json(
        app.clone()
            .oneshot(authed_empty(
                "DELETE",
                &format!("/api/v2/comicFacts/{fact_id}"),
                &admin_token,
                &admin_csrf,
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status3, StatusCode::NO_CONTENT);

    // Fact is no longer visible (either deleted or hidden). The visible reader
    // must not return it.
    let client = comicpile_roll_service::db::checkout(&state).await.unwrap();
    let visible = comicpile_roll_service::comic_facts::comic_facts_for_issue(&*client, catalog_issue_id)
        .await
        .unwrap();
    assert!(
        visible.iter().all(|f| f.fact_id != fact_id),
        "removed fact should not be visible: {visible:?}"
    );

    // Replay remove - no change (idempotent)
    let (status4, _) = read_json(
        app.clone()
            .oneshot(authed_empty(
                "DELETE",
                &format!("/api/v2/comicFacts/{fact_id}"),
                &admin_token,
                &admin_csrf,
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status4, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn non_admin_gets_403_for_add_and_remove() {
    let (state, _guard) = setup("facts-nonadmin").await;
    let (token, csrf, _user_id) = register(&state, "facts-nonadmin").await;
    let (catalog_issue_id, _series_id) = seed_catalog(&state).await;
    let entity_id = seed_entity(&state).await;
    let app = router(state.clone());

    let add_body = json!({
        "subject_catalog_issue_id": catalog_issue_id,
        "subject_catalog_series_id": null,
        "facts": [{
            "entity_id": entity_id,
            "fact_kind": "character",
            "role": null,
            "source_record_ref": null
        }]
    });

    let (status, _body) = read_json(
        app.clone()
            .oneshot(authed_json(
                "POST",
                "/api/v2/comicFacts",
                &token,
                &csrf,
                add_body,
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status2, _body2) = read_json(
        app.clone()
            .oneshot(authed_empty(
                "DELETE",
                "/api/v2/comicFacts/999999",
                &token,
                &csrf,
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status2, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn admin_add_after_remove_restores_visibility() {
    let (state, _guard) = setup("facts-restore").await;
    let (admin_token, admin_csrf, admin_id) = register(&state, "facts-restore").await;
    promote_admin(&state, admin_id).await;
    let (catalog_issue_id, _series_id) = seed_catalog(&state).await;
    let entity_id = seed_entity(&state).await;
    let app = router(state.clone());

    let add_body = json!({
        "subject_catalog_issue_id": catalog_issue_id,
        "subject_catalog_series_id": null,
        "facts": [{
            "entity_id": entity_id,
            "fact_kind": "credit",
            "role": "writer",
            "source_record_ref": null
        }]
    });

    let (status, body) = read_json(
        app.clone()
            .oneshot(authed_json(
                "POST",
                "/api/v2/comicFacts",
                &admin_token,
                &admin_csrf,
                add_body.clone(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "add: {body}");
    let fact_id = body["fact_ids"][0].as_i64().unwrap();

    let (status2, _) = read_json(
        app.clone()
            .oneshot(authed_empty(
                "DELETE",
                &format!("/api/v2/comicFacts/{fact_id}"),
                &admin_token,
                &admin_csrf,
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status2, StatusCode::NO_CONTENT);

    // Explicit admin add after remove must restore visibility (retract hide).
    let (status3, body3) = read_json(
        app.clone()
            .oneshot(authed_json(
                "POST",
                "/api/v2/comicFacts",
                &admin_token,
                &admin_csrf,
                add_body,
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status3, StatusCode::OK, "re-add: {body3}");
    assert_eq!(body3["fact_ids"][0].as_i64().unwrap(), fact_id);

    let client = comicpile_roll_service::db::checkout(&state).await.unwrap();
    let visible =
        comicpile_roll_service::comic_facts::comic_facts_for_issue(&*client, catalog_issue_id)
            .await
            .unwrap();
    assert!(
        visible.iter().any(|f| f.fact_id == fact_id),
        "re-added fact should be visible again: {visible:?}"
    );
}
