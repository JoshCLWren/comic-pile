#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6589: sibling preview must offer unmapped thread siblings
//! that match the selected volume by number, even when the local series identity
//! is missing, and must not report "no matches" when the roster is unavailable.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, test_support, AppState};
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
struct Ctx {
    state: Arc<AppState>,
    token: String,
    csrf: String,
    user_id: i32,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}
async fn setup() -> Ctx {
    let state = test_support::test_state_with_register_budget(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = test_support::reset_for_test(&state).await;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let username = format!("chew6589_{n}_{}", suffix());
    let email = format!("{username}@example.test");
    let register = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/auth/register")
                .header(
                    "x-forwarded-for",
                    format!("2001:db8::{:x}", n.wrapping_add(0x6589)),
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"username": username, "email": email, "password": "password123"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = register.status();
    let csrf = register
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok())
        .find_map(|cookie| cookie.strip_prefix("csrf_token="))
        .and_then(|cookie| cookie.split(';').next())
        .map(str::to_owned)
        .unwrap_or_else(|| panic!("csrf cookie missing (status {status})"));
    let bytes = to_bytes(register.into_body(), usize::MAX).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes).to_string()}));
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["access_token"].as_str().unwrap().to_string();
    let user_id: i32 = state
        .pool
        .get()
        .await
        .expect("pool")
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user row")
        .get(0);
    Ctx {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}
async fn send(state: &Arc<AppState>, req: Request<Body>) -> (StatusCode, Value) {
    let resp = router(state.clone()).oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes).to_string()}));
    (status, body)
}
async fn post_json(ctx: &Ctx, uri: &str, payload: Value) -> (StatusCode, Value) {
    send(
        &ctx.state,
        Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", ctx.token))
            .header("x-csrf-token", &ctx.csrf)
            .header(header::COOKIE, format!("csrf_token={}", ctx.csrf))
            .body(Body::from(payload.to_string()))
            .unwrap(),
    )
    .await
}

fn chew_roster(volume: &str) -> (Value, Vec<Value>) {
    (
        json!({"id": volume, "name": "Chew", "publisher": "Image", "start_year": 2009,
               "count_of_issues": 60, "site_detail_url": format!("https://comicvine.gamespot.com/volume/4050-{volume}/"), "image": null}),
        vec![
            json!({"issue_id": 1, "issue_number": "1", "title": "Taster's Choice, Part 1: Appetizer",
                   "thread_id": null, "thread_title": null, "current_mapping_status": "unresolved",
                   "provider": "comicvine", "external_id": "159233", "classification": "unresolved",
                   "_roster_only": true, "_provider_metadata": {"name":"Taster's Choice, Part 1: Appetizer","issue_number":"1"}}),
            json!({"issue_id": 2, "issue_number": "2", "title": "Taster's Choice, Part 2: The Last Supper",
                   "thread_id": null, "thread_title": null, "current_mapping_status": "unresolved",
                   "provider": "comicvine", "external_id": "159234", "classification": "unresolved",
                   "_roster_only": true, "_provider_metadata": {"name":"Taster's Choice, Part 2: The Last Supper","issue_number":"2"}}),
        ],
    )
}

async fn seed_chew(
    ctx: &Ctx,
    thread_id: i32,
    issue1: i32,
    issue2: i32,
    volume: &str,
    insert_series_identity: bool,
) {
    let (series_sql, series_select) = if insert_series_identity {
        (
            format!(
                "WITH series_identity AS (
                    INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                    VALUES ('comicvine', 'series', '{volume}', '{{\"name\":\"Chew\",\"publisher\":{{\"name\":\"Image\"}},\"start_year\":2009}}'::jsonb, now(), now())
                    RETURNING id
                ), issue_identity AS ("
            ),
            "FROM issue_identity;".to_string(),
        )
    } else {
        (
            "WITH issue_identity AS (".to_string(),
            "FROM issue_identity;".to_string(),
        )
    };
    let sql = format!(
        r#"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, created_at, is_blocked, is_test, manual_creator_credits, queue_position_is_manual)
        VALUES ({thread_id}, {uid}, 'Chew', 0, 1, 'active', 2, now(), false, false, '[]', false);
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES ({issue1}, {thread_id}, '1', 'unread', now(), 1), ({issue2}, {thread_id}, '2', 'unread', now(), 2);
        {series_sql}
            INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES ('comicvine', 'issue', '159233', '{{"name":"Taster''s Choice, Part 1: Appetizer","issue_number":"1","volume":{{"id":{volume},"name":"Chew"}}}}'::jsonb, now(), now())
            RETURNING id
        )
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, evidence_source, confidence, evidence_json, created_at, updated_at)
        SELECT {issue1}, id, 'confirmed', 'manual', 1.0, '{{}}'::json, now(), now() {series_select}
        "#,
        uid = ctx.user_id
    );
    let conn = ctx.state.pool.get().await.expect("pool");
    conn.batch_execute(&sql).await.expect("seed chew");
    // drop conn before handler
}

#[tokio::test]
async fn preview_offers_unmapped_sibling_when_series_identity_exists() {
    let ctx = setup().await;
    let volume = "6589001";
    let (info, roster) = chew_roster(volume);
    test_support::install_test_volume_roster(volume, info, roster);
    seed_chew(&ctx, 65890, 6589001, 6589002, volume, true).await;

    let (status, body) = post_json(
        &ctx,
        "/api/v2/seriesMappings:preview",
        json!({"origin_issue_id": 6589001, "provider": "comicvine", "provider_series_external_id": volume}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    let row = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["issue_id"] == 6589002)
        .expect("issue #2 row");
    assert_eq!(row["classification"], "safe_exact_match", "{row}");
    assert_eq!(row["default_selected"], true, "{row}");
    test_support::clear_test_volume_roster(volume);
}

#[tokio::test]
async fn preview_offers_unmapped_sibling_when_series_identity_missing() {
    let ctx = setup().await;
    let volume = "6589003";
    let (info, roster) = chew_roster(volume);
    test_support::install_test_volume_roster(volume, info, roster);
    seed_chew(&ctx, 65892, 6589201, 6589202, volume, false).await;

    let (status, body) = post_json(
        &ctx,
        "/api/v2/seriesMappings:preview",
        json!({"origin_issue_id": 6589201, "provider": "comicvine", "provider_series_external_id": volume}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["scope"]["status"], "available", "{body}");
    let row = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["issue_id"] == 6589202)
        .expect("issue #2 row");
    assert_eq!(row["classification"], "safe_exact_match", "{row}");
    assert_eq!(row["default_selected"], true, "{row}");
    test_support::clear_test_volume_roster(volume);
}

#[tokio::test]
async fn preview_surfaces_roster_failure_instead_of_no_matches() {
    let ctx = setup().await;
    // No test roster installed and no API key => provider unavailable.
    let previous = std::env::var("COMICVINE_API_KEY").ok();
    std::env::remove_var("COMICVINE_API_KEY");
    seed_chew(&ctx, 65891, 6589101, 6589102, "6589002", true).await;

    let (status, body) = post_json(
        &ctx,
        "/api/v2/seriesMappings:preview",
        json!({"origin_issue_id": 6589101, "provider": "comicvine", "provider_series_external_id": "6589002"}),
    )
    .await;
    match previous {
        Some(v) => std::env::set_var("COMICVINE_API_KEY", v),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
    // Must not be 200 with "no matches" / empty safe rows; must signal failure.
    assert_ne!(
        status,
        StatusCode::OK,
        "must not silently report no matches: {body}"
    );
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
}
