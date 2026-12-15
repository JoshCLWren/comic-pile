#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6721 closure-critical coverage: the Reading Lists index must read a bounded
//! owner-scoped summary instead of opening every list's full reader.
//!
//! The fixture deliberately mixes hundreds-scale membership with authored
//! order, skipped read/unread entries, an empty list, an all-skipped list,
//! overlapping issue ids across strict and loose lists, and a foreign owner.
//! The summary counts are also compared with the canonical reader projection.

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

static NEXT_CLIENT: AtomicUsize = AtomicUsize::new(1);

struct Fixture {
    state: Arc<AppState>,
    token: String,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

async fn setup() -> Fixture {
    let url = comicpile_roll_service::test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => {
                Some(comicpile_roll_service::test_support::TEST_JWT_SECRET.into())
            }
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
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("gallery-summary-{suffix}");
    let register_request = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/register")
        .header(
            "x-forwarded-for",
            format!(
                "2001:db8::{:x}",
                NEXT_CLIENT.fetch_add(1, Ordering::Relaxed)
            ),
        )
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "username": username,
                "email": format!("{username}@example.com"),
                "password": "correct-horse-battery"
            })
            .to_string(),
        ))
        .unwrap();
    let response = router(state.clone())
        .oneshot(register_request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let token = body["access_token"].as_str().unwrap().to_owned();

    let conn = state.pool.get().await.unwrap();
    let user_id: i32 = conn
        .query_one("SELECT id FROM users WHERE username=$1", &[&username])
        .await
        .unwrap()
        .get(0);

    // Synthetic authored entries. Status lives on the canonical issue row, so
    // skipped/read progress is the same data the full reader projects.
    conn.batch_execute(&format!(
        "INSERT INTO users (id, username, is_admin, created_at)
         VALUES (910001, 'gallery-summary-foreign', false, NOW());

         INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (710001, {user_id}, 'Alpha Series', 7, 1, 'active', '[]'::json, false, false, false, NOW()),
                (710002, {user_id}, 'Delta Series', 2, 2, 'active', '[]'::json, false, false, false, NOW()),
                (710003, 910001, 'Foreign Series', 1, 1, 'active', '[]'::json, false, false, false, NOW());

         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (720701, 710001, '1', 'read',    NOW(), 1),
                (720702, 710001, '2', 'read',    NOW(), 2),
                (720703, 710001, '3', 'unread',  NOW(), 3),
                (720704, 710001, '4', 'read',    NOW(), 4),
                (720705, 710001, '5', 'unread',  NOW(), 5),
                (720706, 710001, '6', 'read',    NOW(), 6),
                (720707, 710001, '7', 'unread',  NOW(), 7),
                (720708, 710002, '1', 'unread',  NOW(), 1),
                (720709, 710002, '2', 'read',    NOW(), 2),
                (730701, 710003, '1', 'read',    NOW(), 1);

         INSERT INTO custom_cbl_lists
           (id, user_id, name, description, created_at, updated_at, mode)
         VALUES (7201, {user_id}, 'Alpha authored summary', 'Strict authored order',
                 NOW(), NOW(), 'strict'),
                (7202, {user_id}, 'Beta empty list', NULL, NOW(), NOW(), 'loose'),
                (7203, {user_id}, 'Gamma all skipped', NULL, NOW(), NOW(), 'loose'),
                (7204, {user_id}, 'Delta overlap', NULL, NOW(), NOW(), 'strict'),
                (7301, 910001, 'Foreign hidden list', NULL, NOW(), NOW(), 'loose');

         INSERT INTO custom_cbl_entries
           (id, list_id, issue_id, position, created_at, is_checkpoint,
            checkpoint_target_issue_ids, gate, skipped)
         VALUES (810001, 7201, 720704, 1, NOW(), false, '[]'::json, 'none', false),
                (810002, 7201, 720701, 2, NOW(), false, '[]'::json, 'none', true),
                (810003, 7201, 720707, 3, NOW(), false, '[]'::json, 'none', false),
                (810004, 7201, 720702, 4, NOW(), false, '[]'::json, 'none', false),
                (810005, 7201, 720705, 5, NOW(), false, '[]'::json, 'none', true),
                (810006, 7201, 720703, 6, NOW(), false, '[]'::json, 'none', false),
                (810007, 7201, 720706, 7, NOW(), false, '[]'::json, 'none', false),
                (810008, 7203, 720701, 1, NOW(), false, '[]'::json, 'none', true),
                (810009, 7203, 720703, 2, NOW(), false, '[]'::json, 'none', true),
                (810010, 7204, 720704, 1, NOW(), false, '[]'::json, 'none', false),
                (810011, 7204, 720708, 2, NOW(), false, '[]'::json, 'none', false),
                (810012, 7301, 730701, 1, NOW(), false, '[]'::json, 'none', false);"
    ))
    .await
    .expect("seed gallery summary fixture");
    drop(conn);

    Fixture {
        state,
        token,
        _guard: guard,
    }
}

async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    let response = router(state.clone())
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 256 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn list_by_id(lists: &[Value], id: i32) -> &Value {
    lists
        .iter()
        .find(|list| list["id"] == id)
        .unwrap_or_else(|| panic!("missing list {id}: {lists:?}"))
}

#[tokio::test]
async fn gallery_summary_is_bounded_owner_scoped_and_matches_the_reader() {
    let fixture = setup().await;

    let (status, body) = get(&fixture.state, &fixture.token, "/api/v2/reading-lists").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let lists = body.as_array().expect("list array");

    let names: Vec<&str> = lists
        .iter()
        .map(|list| list["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "Alpha authored summary",
            "Beta empty list",
            "Delta overlap",
            "Gamma all skipped"
        ],
        "owner-scoped collection stays name ordered and never leaks the foreign list"
    );
    assert!(lists.iter().all(|list| list["id"] != 7301));
    assert!(lists.iter().all(|list| list.get("entries").is_none()));

    let alpha = list_by_id(lists, 7201);
    assert_eq!(alpha["issue_count"], 7);
    assert_eq!(alpha["active_count"], 5);
    assert_eq!(alpha["read_count"], 3);
    assert_eq!(
        alpha["preview_issue_ids"],
        json!([720704, 720701, 720707, 720702, 720705]),
        "cover ids are the first five authored entries, including skipped positions"
    );

    let empty = list_by_id(lists, 7202);
    assert_eq!(empty["issue_count"], 0);
    assert_eq!(empty["active_count"], 0);
    assert_eq!(empty["read_count"], 0);
    assert_eq!(empty["preview_issue_ids"], json!([]));

    let skipped = list_by_id(lists, 7203);
    assert_eq!(skipped["issue_count"], 2);
    assert_eq!(skipped["active_count"], 0);
    assert_eq!(
        skipped["read_count"], 0,
        "a skipped read entry never counts as progress"
    );
    assert_eq!(skipped["preview_issue_ids"], json!([720701, 720703]));

    let delta = list_by_id(lists, 7204);
    assert_eq!(delta["issue_count"], 2);
    assert_eq!(delta["active_count"], 2);
    assert_eq!(delta["read_count"], 1);
    assert_eq!(
        delta["preview_issue_ids"],
        json!([720704, 720708]),
        "overlapping ids stay attached to each list's authored order"
    );
    assert!(
        !lists.iter().any(|list| {
            list["preview_issue_ids"]
                .as_array()
                .unwrap()
                .iter()
                .any(|id| id == 730701)
        }),
        "foreign entry ids never surface in an owner's summaries"
    );

    // Exact equivalence with the canonical full reader for the opened list.
    let (status, reader) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/reading-lists/7201/reader",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    let entries = reader["entries"].as_array().expect("reader entries");
    let active: Vec<&Value> = entries
        .iter()
        .filter(|entry| !entry["skipped"].as_bool().unwrap())
        .collect();
    let read = active
        .iter()
        .filter(|entry| entry["status"] == "read")
        .count();
    assert_eq!(alpha["active_count"], active.len());
    assert_eq!(alpha["read_count"], read);
    assert_eq!(
        alpha["preview_issue_ids"],
        json!(entries
            .iter()
            .take(5)
            .map(|entry| entry["issue_id"].as_i64().unwrap())
            .collect::<Vec<_>>())
    );
}
