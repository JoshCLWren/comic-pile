#![allow(clippy::unwrap_used, clippy::expect_used)]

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

async fn setup() -> (
    Arc<AppState>,
    String,
    String,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let username = format!("rp6394-{n}");
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO users (username, password_hash) VALUES ($1, $2)",
        &[&username, &"hash"],
    )
    .await
    .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = jsonwebtoken::EncodingKey::from_secret(
        comicpile_roll_service::test_support::TEST_JWT_SECRET.as_bytes(),
    )
    .unwrap();
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &json!({"sub": username, "jti": format!("j-{n}"), "type": "access", "exp": now + 3600}),
        &key,
    )
    .unwrap();
    (state, token, "csrf".to_string(), guard)
}

async fn get(state: &Arc<AppState>, token: &str, path: &str) -> (StatusCode, Value) {
    let resp = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = serde_json::from_slice(&body)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&body).to_string()}));
    (status, v)
}

async fn post_json(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let resp = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-csrf-token", csrf)
                // csrf_middleware requires the cookie/header pair to match
                // (native/roll-service/src/auth/middleware.rs).
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = serde_json::from_slice(&body)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&body).to_string()}));
    (status, v)
}

async fn delete(state: &Arc<AppState>, token: &str, csrf: &str, path: &str) -> (StatusCode, Value) {
    let resp = router(state.clone())
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header("x-csrf-token", csrf)
                .header(header::COOKIE, format!("csrf_token={csrf}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = serde_json::from_slice(&body)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&body).to_string()}));
    (status, v)
}

async fn seed_cbl(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
         VALUES (1, '/mnt/bigdata/CBL-ReadingLists', 'rev-1', NOW(), NOW(), NOW()) ON CONFLICT DO NOTHING;
         INSERT INTO cbl_source_lists (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
         VALUES (1, 1, '/mnt/bigdata/CBL-ReadingLists/DC/Mister Miracle (1989)/Mister Miracle.cbl', 'Mister Miracle 1989', 5, 'h-mm', 'rev-1', TRUE, NOW(), NOW()) ON CONFLICT DO NOTHING;
         INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES (1,'comicvine','issue','4000-123','{}'::json,NOW(),NOW()),(2,'comicvine','series','4050-9','{}'::json,NOW(),NOW()) ON CONFLICT DO NOTHING;
         INSERT INTO cbl_source_entries (id, list_id, \"position\", series_name, issue_number, volume_year, publication_year, external_issue_identity_id, external_series_identity_id, created_at)
         VALUES (1,1,0,'Mister Miracle','1',1989,1989,1,2,NOW()),(2,1,1,'Mister Miracle','2',1989,1989,1,2,NOW()) ON CONFLICT DO NOTHING;",
    ).await.unwrap();
}

/// #6394: adoption must leave one authoritative list; ambiguous plans can be
/// resolved by explicit source decision (relink) previewing surviving refs.
#[tokio::test]
async fn adoption_replaces_prior_authority_and_relink_resolves_ambiguity() {
    let (state, token, csrf, _guard) = setup().await;
    seed_cbl(&state).await;
    let (status, me) = get(&state, &token, "/api/v2/auth/me").await;
    assert_eq!(status, StatusCode::OK, "{me}");
    let user_id = me["id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();
    for (lid, name) in [(639410_i32, "Old"), (639420, "A"), (639421, "B")] {
        conn.execute("INSERT INTO custom_cbl_lists (id,user_id,name,mode,created_at,updated_at) VALUES ($1,$2,$3,'loose',NOW(),NOW())", &[&lid,&user_id,&name]).await.unwrap();
    }
    for (pid, name) in [(639411_i32, "Plan"), (639422, "Ambig")] {
        conn.execute("INSERT INTO continuity_plans (id,user_id,name,ordering_mode,lanes_json,nodes_json,created_at,updated_at) VALUES ($1,$2,$3,'informational','[{\"id\":\"default\",\"name\":\"Default\",\"order\":0}]'::jsonb,'[]'::jsonb,NOW(),NOW())", &[&pid,&user_id,&name]).await.unwrap();
    }
    for (pid, lid) in [(639411_i32, 639410_i32), (639422, 639420), (639422, 639421)] {
        let p = format!("custom-cbl:{lid}");
        conn.execute("INSERT INTO reading_plan_sources (plan_id,raw_source_path,custom_cbl_list_id,recorded_at) VALUES ($1,$2,$3,NOW())", &[&pid,&p,&lid]).await.unwrap();
    }
    drop(conn);

    let (s, b) = post_json(&state, &token, &csrf, "/api/v2/reading-lists/1/reading-plans/639411/adoption-commits", json!({"entry_decisions":{},"series_decisions":[],"series_overrides":[{"cbl_position":0,"decision":"include"},{"cbl_position":1,"decision":"exclude"}],"content_hash":"h-mm","revision_sha":"rev-1"})).await;
    assert_eq!(s, StatusCode::OK, "{s} {b}");

    let conn = state.pool.get().await.unwrap();
    let linked: Vec<i32> = conn.query("SELECT custom_cbl_list_id FROM reading_plan_sources WHERE plan_id=639411 AND custom_cbl_list_id IS NOT NULL", &[]).await.unwrap().iter().map(|r| r.get(0)).collect();
    assert_eq!(linked.len(), 1, "one authority expected: {linked:?}");
    assert_ne!(linked[0], 639410);
    // #6394: the superseded authority is removable ("relink first" must not be
    // demanded of a plan adoption already resolved), while the surviving
    // authority stays protected.
    let surviving = linked[0];
    drop(conn);
    let (s, b) = delete(&state, &token, &csrf, "/api/v2/reading-lists/639410").await;
    assert_eq!(s, StatusCode::NO_CONTENT, "superseded list: {s} {b}");
    let (s, b) = delete(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/reading-lists/{surviving}"),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "active authority must stay protected: {s} {b}"
    );

    let (s, preview) = get(&state, &token, "/api/v2/continuity-plans/639422/recovery").await;
    assert_eq!(s, StatusCode::OK, "{preview}");
    assert_eq!(preview["status"], "ambiguous");
    let plan_updated_at = preview["plan_updated_at"].as_str().unwrap().to_string();
    let list_updated_at = preview["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["list_id"] == 639420)
        .unwrap()["list_updated_at"]
        .as_str()
        .unwrap()
        .to_string();
    let (s, b) = post_json(&state, &token, &csrf, "/api/v2/continuity-plans/639422/recovery", json!({"list_id":639420,"expected_plan_updated_at":plan_updated_at,"expected_list_updated_at":list_updated_at,"confirm":true})).await;
    assert_eq!(s, StatusCode::OK, "{s} {b}");
    let (s, after) = get(&state, &token, "/api/v2/continuity-plans/639422/recovery").await;
    assert_eq!(s, StatusCode::OK, "{after}");
    assert_eq!(after["status"], "linked");
    assert_eq!(after["linked_list_id"], 639420);
    // The explicit source decision also makes the displaced authority
    // removable, while the chosen authority stays protected.
    let (s, b) = delete(&state, &token, &csrf, "/api/v2/reading-lists/639421").await;
    assert_eq!(s, StatusCode::NO_CONTENT, "superseded list: {s} {b}");
    let (s, b) = delete(&state, &token, &csrf, "/api/v2/reading-lists/639420").await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "chosen authority must stay protected: {s} {b}"
    );
}
