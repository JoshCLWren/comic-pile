#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5960 closure-critical verification for story-arc grouping and reviewed
//! Reading List creation. Every test runs the mounted Rust router against a
//! disposable local PostgreSQL loaded from the canonical migrations. No
//! provider call, production data or other reader's row is used.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{config::Config, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

const PASSWORD: &str = "correct-horse-battery";
static NEXT_IP: AtomicU16 = AtomicU16::new(420);

type Conn = deadpool_postgres::Object;

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .expect("story arc test config"),
    ))
}

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = state(&url);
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
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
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

struct Reader {
    token: String,
    csrf: String,
    id: i32,
}

async fn register(state: &Arc<AppState>, label: &str) -> Reader {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("{label}-{suffix}");
    let ip = NEXT_IP.fetch_add(1, Ordering::Relaxed);
    let (status, body, cookies) = send(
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
                    "password": PASSWORD,
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let conn = state.pool.get().await.unwrap();
    let id = conn
        .query_one("SELECT id FROM users WHERE username=$1", &[&username])
        .await
        .unwrap()
        .get(0);
    Reader {
        token: body["access_token"].as_str().unwrap().to_owned(),
        csrf: cookie_value(&cookies, "csrf_token").expect("csrf cookie"),
        id,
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

async fn seed_issue(state: &Arc<AppState>, owner: i32, number: &str) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let thread: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, user_id, created_at)
             VALUES ($1,'comic',0,0,'active',$2,NOW()) RETURNING id",
            &[&format!("Series {number}"), &owner],
        )
        .await
        .unwrap()
        .get(0);
    conn.query_one(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
         VALUES ($1,$2,'unread',NOW(),$3) RETURNING id",
        &[&thread, &number, &(1_i32)],
    )
    .await
    .unwrap()
    .get(0)
}

/// One confirmed ComicVine issue identity carrying a story-arc reference.
async fn seed_identity(
    state: &Arc<AppState>,
    external_id: &str,
    arc_id: i32,
    arc_name: &str,
    arc_number: Option<&str>,
    cover_date: Option<&str>,
) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let metadata = json!({
        "story_arc_credits": [{"id": arc_id, "name": arc_name}],
        "story_arc_number": arc_number,
        "cover_date": cover_date,
        "issue_number": "1",
        "volume": {"name": "Synthetic Series"},
    });
    conn.query_one(
        "INSERT INTO external_identities
           (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
         VALUES ('comicvine','issue',$1,NULL,$2::text::json,NOW(),NOW())
         ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity
         DO UPDATE SET metadata_json=EXCLUDED.metadata_json, updated_at=NOW()
         RETURNING id",
        &[&external_id, &metadata.to_string()],
    )
    .await
    .unwrap()
    .get(0)
}

async fn confirm(state: &Arc<AppState>, issue_id: i32, identity_id: i32) {
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
           (issue_id, external_identity_id, status, evidence_source, evidence_json, confidence, created_at, updated_at)
         VALUES ($1,$2,'confirmed','seed','{}'::json,0.9,NOW(),NOW())",
        &[&issue_id, &identity_id],
    )
    .await
    .unwrap();
}

async fn seed_history(state: &Arc<AppState>, user_id: i32) -> i32 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "INSERT INTO sessions (started_at, start_die, user_id) VALUES (NOW(),1,$1) RETURNING id",
        &[&user_id],
    )
    .await
    .unwrap()
    .get(0)
}

fn member(group: &Value, issue_id: i32) -> Option<&Value> {
    group["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|value| value["issue_id"].as_i64() == Some(issue_id as i64))
}

#[tokio::test]
async fn groups_multiple_arcs_with_unowned_references_and_exact_pagination() {
    let (state, _guard) = database().await;
    let reader = register(&state, "arc-groups").await;

    let first = seed_issue(&state, reader.id, "1").await;
    let second = seed_issue(&state, reader.id, "2").await;
    let other = seed_issue(&state, reader.id, "3").await;
    let duplicate = seed_issue(&state, reader.id, "4").await;
    let arc_ten = seed_identity(
        &state,
        "4000-1",
        10,
        "Arc Ten",
        Some("1"),
        Some("2020-01-01"),
    )
    .await;
    let arc_ten_two = seed_identity(
        &state,
        "4000-2",
        10,
        "Arc Ten",
        Some("2"),
        Some("2020-02-01"),
    )
    .await;
    let arc_twenty = seed_identity(
        &state,
        "4000-3",
        20,
        "Arc Twenty",
        Some("1"),
        Some("2021-01-01"),
    )
    .await;
    seed_identity(
        &state,
        "4000-9",
        10,
        "Arc Ten",
        Some("3"),
        Some("2020-03-01"),
    )
    .await;
    confirm(&state, first, arc_ten).await;
    confirm(&state, second, arc_ten_two).await;
    confirm(&state, other, arc_twenty).await;
    // A duplicate reference: the same provider identity confirmed on a second
    // owned issue must not inflate the owned-member count.
    confirm(&state, duplicate, arc_ten_two).await;

    let (status, page) = authed(
        &state,
        "GET",
        "/api/v2/storyArcGroups?page_size=1",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let groups = page["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{page}");
    let group = &groups[0];
    assert_eq!(group["comicvine_arc_id"], 10);
    assert_eq!(group["name"], "Arc Ten");
    assert_eq!(group["total_reference_count"], 3, "{group}");
    assert_eq!(group["owned_reference_count"], 2, "{group}");
    assert_eq!(group["unowned_reference_count"], 1, "{group}");
    assert_eq!(group["order_known"], true, "{group}");
    assert_eq!(group["members"].as_array().unwrap().len(), 3);
    assert_eq!(
        member(group, first).unwrap()["order_key"],
        "a00000000000000000001"
    );
    assert!(
        member(group, duplicate).is_none(),
        "duplicate reference leaked"
    );
    let unowned = group["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|value| value["comicvine_issue_id"] == "4000-9")
        .unwrap();
    assert!(unowned["issue_id"].is_null(), "{unowned}");
    assert!(unowned["comicvine_url"].is_null(), "{unowned}");
    let token = page["next_page_token"].as_str().expect("next page token");

    let (status, page_two) = authed(
        &state,
        "GET",
        &format!("/api/v2/storyArcGroups?page_size=1&page_token={token}"),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page_two}");
    let second_page = page_two["groups"].as_array().unwrap();
    assert_eq!(second_page.len(), 1, "{page_two}");
    assert_eq!(second_page[0]["comicvine_arc_id"], 20);
    assert!(page_two["next_page_token"].is_null(), "{page_two}");
}

#[tokio::test]
async fn explicit_reviewed_creation_preserves_order_history_and_collection() {
    let (state, _guard) = database().await;
    let reader = register(&state, "arc-create").await;
    let first = seed_issue(&state, reader.id, "1").await;
    let second = seed_issue(&state, reader.id, "2").await;
    let identity_one = seed_identity(&state, "5000-1", 50, "Arc Fifty", None, None).await;
    let identity_two = seed_identity(&state, "5000-2", 50, "Arc Fifty", None, None).await;
    confirm(&state, first, identity_one).await;
    confirm(&state, second, identity_two).await;
    let history = seed_history(&state, reader.id).await;

    let (status, page) = authed(&state, "GET", "/api/v2/storyArcGroups", &reader, None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let group = &page["groups"][0];
    assert_eq!(group["comicvine_arc_id"], 50);
    assert_eq!(group["order_known"], false, "{group}");
    let revision = group["revision"].as_str().unwrap().to_owned();
    let uri = "/api/v2/storyArcGroups:createReadingList";

    // No write without the explicit reviewed signal.
    let (status, body) = authed(
        &state,
        "POST",
        uri,
        &reader,
        Some(json!({"comicvine_arc_id": 50, "expected_revision": revision})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        body["detail"]["code"], "story_arc_creation_confirmation_required",
        "{body}"
    );

    // Unknown provider order cannot silently become a reading order.
    let (status, body) = authed(
        &state,
        "POST",
        uri,
        &reader,
        Some(json!({"comicvine_arc_id": 50, "confirm": true, "expected_revision": revision})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        body["detail"]["code"], "story_arc_reviewed_order_required",
        "{body}"
    );

    // A stale preview is rejected even with a reviewed order.
    let (status, body) = authed(
        &state,
        "POST",
        uri,
        &reader,
        Some(json!({
            "comicvine_arc_id": 50,
            "confirm": true,
            "expected_revision": "stale",
            "issue_ids": [second, first],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        body["detail"]["code"], "story_arc_revision_conflict",
        "{body}"
    );

    // Explicit confirmation plus the reader's reviewed order creates a
    // canonical Reading List in the existing editor table.
    let (status, list) = authed(
        &state,
        "POST",
        uri,
        &reader,
        Some(json!({
            "comicvine_arc_id": 50,
            "confirm": true,
            "expected_revision": revision,
            "issue_ids": [second, first],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{list}");
    assert_eq!(list["user_id"], reader.id);
    assert_eq!(list["mode"], "loose");
    assert_eq!(list["issue_count"], 2, "{list}");
    let entries = list["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["issue_id"], second as u64);
    assert_eq!(entries[1]["issue_id"], first as u64);
    assert!(
        entries.iter().all(|entry| entry["gate"] == "none"),
        "{list}"
    );
    assert!(list["warnings"].as_array().unwrap()[0]
        .as_str()
        .unwrap()
        .contains("reviewed by the reader"));
    let list_id = list["id"].as_i64().unwrap() as i32;

    // The existing Reading List editor sees the created list.
    let (status, fetched) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{list_id}"),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert_eq!(fetched["id"], list_id);

    let conn: Conn = state.pool.get().await.unwrap();
    assert_eq!(
        conn.query_one(
            "SELECT count(*)::int FROM custom_cbl_source_links WHERE custom_cbl_list_id=$1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get::<_, i32>(0),
        0,
        "story arc creation must not fabricate CBL provenance"
    );
    assert_eq!(
        conn.query_one(
            "SELECT count(*)::int FROM sessions WHERE id=$1",
            &[&history]
        )
        .await
        .unwrap()
        .get::<_, i32>(0),
        1,
        "reading history was removed"
    );
    let statuses: Vec<String> = conn
        .query(
            "SELECT status FROM issues WHERE id=ANY($1::int[]) ORDER BY id",
            &[&vec![first, second]],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        statuses,
        vec!["unread", "unread"],
        "issue state was changed"
    );
}

#[tokio::test]
async fn deterministic_arc_order_needs_no_reviewed_override_but_owners_are_isolated() {
    let (state, _guard) = database().await;
    let reader = register(&state, "arc-deterministic").await;
    let outsider = register(&state, "arc-outsider").await;
    let first = seed_issue(&state, reader.id, "1").await;
    let second = seed_issue(&state, reader.id, "2").await;
    let identity_one = seed_identity(
        &state,
        "6000-1",
        60,
        "Arc Sixty",
        Some("1"),
        Some("2022-01-01"),
    )
    .await;
    let identity_two = seed_identity(
        &state,
        "6000-2",
        60,
        "Arc Sixty",
        Some("2"),
        Some("2022-02-01"),
    )
    .await;
    confirm(&state, first, identity_one).await;
    confirm(&state, second, identity_two).await;
    // An unconfirmed mapping must never surface as an owned arc member.
    let stray = seed_issue(&state, reader.id, "9").await;
    let stray_identity = seed_identity(&state, "6000-9", 61, "Arc Sixty One", None, None).await;
    state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO issue_external_identity_mappings
               (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
             VALUES ($1,$2,'candidate','seed','{}'::json,NOW(),NOW())",
            &[&stray, &stray_identity],
        )
        .await
        .unwrap();

    let (status, page) = authed(&state, "GET", "/api/v2/storyArcGroups", &reader, None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let group = &page["groups"][0];
    assert_eq!(group["comicvine_arc_id"], 60, "{page}");
    assert_eq!(group["order_known"], true, "{group}");
    let revision = group["revision"].as_str().unwrap().to_owned();

    let (status, list) = authed(
        &state,
        "POST",
        "/api/v2/storyArcGroups:createReadingList",
        &reader,
        Some(json!({"comicvine_arc_id": 60, "confirm": true, "expected_revision": revision})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{list}");
    let entries = list["entries"].as_array().unwrap();
    assert_eq!(entries[0]["issue_id"], first as u64, "{list}");
    assert_eq!(entries[1]["issue_id"], second as u64, "{list}");

    // Another reader sees neither the grouped arc nor the created list.
    let (status, foreign) = authed(&state, "GET", "/api/v2/storyArcGroups", &outsider, None).await;
    assert_eq!(status, StatusCode::OK, "{foreign}");
    assert_eq!(foreign["groups"].as_array().unwrap().len(), 0, "{foreign}");
    let (status, forbidden) = authed(
        &state,
        "POST",
        "/api/v2/storyArcGroups:createReadingList",
        &outsider,
        Some(json!({"comicvine_arc_id": 60, "confirm": true, "expected_revision": revision})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{forbidden}");
    let list_id = list["id"].as_i64().unwrap() as i32;
    let (status, missing) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{list_id}"),
        &outsider,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
}

#[tokio::test]
async fn a_provider_identity_confirmed_by_another_reader_stays_unowned_and_uninsertable() {
    let (state, _guard) = database().await;
    let reader = register(&state, "arc-owner-scope").await;
    let outsider = register(&state, "arc-foreign").await;
    let owned_issue = seed_issue(&state, reader.id, "1").await;
    let foreign_issue = seed_issue(&state, outsider.id, "2").await;
    let identity_one = seed_identity(&state, "7000-1", 70, "Arc Seventy", Some("1"), None).await;
    let identity_two = seed_identity(&state, "7000-2", 70, "Arc Seventy", Some("2"), None).await;
    confirm(&state, owned_issue, identity_one).await;
    confirm(&state, foreign_issue, identity_two).await;

    let (status, page) = authed(&state, "GET", "/api/v2/storyArcGroups", &reader, None).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let group = &page["groups"][0];
    assert_eq!(group["comicvine_arc_id"], 70, "{group}");
    assert_eq!(group["owned_reference_count"], 1, "{group}");
    assert_eq!(group["unowned_reference_count"], 1, "{group}");
    let foreign = group["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|value| value["comicvine_issue_id"] == "7000-2")
        .expect("provider reference is still projected");
    assert!(
        foreign["issue_id"].is_null(),
        "foreign issue id leaked: {foreign}"
    );
    assert!(
        foreign["thread_id"].is_null(),
        "foreign thread id leaked: {foreign}"
    );
    let revision = group["revision"].as_str().unwrap().to_owned();

    // The reviewed order must contain exactly this reader's owned issues.
    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/storyArcGroups:createReadingList",
        &reader,
        Some(json!({
            "comicvine_arc_id": 70,
            "confirm": true,
            "expected_revision": revision,
            "issue_ids": [foreign_issue, owned_issue],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(
        body["detail"]["code"], "story_arc_reviewed_order_invalid",
        "{body}"
    );
}

#[tokio::test]
async fn invalid_pagination_and_unknown_issue_ids_are_rejected() {
    let (state, _guard) = database().await;
    let reader = register(&state, "arc-validation").await;
    let (status, body) = authed(
        &state,
        "GET",
        "/api/v2/storyArcGroups?page_size=51",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = authed(
        &state,
        "GET",
        "/api/v2/storyArcGroups?page_token=not-base64",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/storyArcGroups:createReadingList",
        &reader,
        Some(json!({"comicvine_arc_id": 999, "confirm": true, "expected_revision": "x"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}
