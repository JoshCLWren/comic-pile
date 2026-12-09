#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Native HTTP regressions for Custom CBL apply side effects.
//!
//! Apply persists the merged Reading Plan document and its membership overlay.
//! It must not compile plan-owned continuity rules into canonical
//! `dependencies`: Roll eligibility comes only from the canonical Reading List
//! evaluator.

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
    csrf: String,
    user_id: i32,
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
            _ => None,
        })
        .unwrap(),
    ));
    let guard = comicpile_roll_service::test_support::reset_for_test(&state).await;

    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("custom-cbl-apply-{suffix}");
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
    let status = response.status();
    let csrf = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|value| value.strip_prefix("csrf_token="))
        .and_then(|value| value.split(';').next())
        .unwrap()
        .to_owned();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["access_token"].as_str().unwrap().to_owned();

    let conn = state.pool.get().await.unwrap();
    let row = conn
        .query_one("SELECT id FROM users WHERE username = $1", &[&username])
        .await
        .expect("registered user row");
    let user_id: i32 = row.get(0);
    conn.batch_execute(&format!(
        "INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status,
            manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (910101, {user_id}, 'Saga', 2, 1, 'active',
                 '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (910201, 910101, '7', 'unread', NOW(), 1);"
    ))
    .await
    .expect("seed apply fixture");
    drop(conn);

    Fixture {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

async fn post(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("x-csrf-token", csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

#[tokio::test]
async fn apply_neither_inserts_nor_retires_dependencies() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (910203, 910101, '8', 'unread', NOW(), 2),
               (910204, 910101, '9', 'unread', NOW(), 3);

        INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
        VALUES (920005, {}, 'Dependency preservation target', 'strict_sequential',
                '[]'::json, '[]'::json, NOW(), NOW());

        -- Plan-owned state from an earlier compiled apply: its checkpoint pair
        -- is absent from the new merged document, so the removed compiler would
        -- delete the rule and retire this canonical edge.
        INSERT INTO continuity_rules
           (id, user_id, source_type, source_id, target_type, target_id,
            satisfaction_type, checkpoint_issue_id, note, created_at, updated_at)
        VALUES (930001, {}, 'issue', 910201, 'issue', 910204,
                'checkpoint', 910201, 'continuity-plan:920005', NOW(), NOW());

        INSERT INTO dependencies
           (id, created_at, source_issue_id, target_issue_id, note)
        VALUES (940001, NOW(), 910201, 910204, 'canonical:rule:930001');
        "#,
        fixture.user_id, fixture.user_id
    ))
    .await
    .expect("seed plan-owned dependency state");
    let before: Vec<(i32, i32, i32, Option<String>)> = conn
        .query(
            "SELECT id, source_issue_id, target_issue_id, note FROM dependencies ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    drop(conn);

    let (status, list) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        "/api/v2/reading-lists",
        json!({
            "name": "Dependency preservation source",
            "mode": "strict",
            "issue_ids": [910201, 910203],
            "checkpoint_issue_ids": [910201]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{list}");
    let list_id = list["id"].as_i64().unwrap();

    let (status, body) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        &format!("/api/v2/reading-lists/{list_id}/reading-plans/920005/applications"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added_issue_ids"], json!([910201, 910203]));

    let conn = fixture.state.pool.get().await.unwrap();
    let after: Vec<(i32, i32, i32, Option<String>)> = conn
        .query(
            "SELECT id, source_issue_id, target_issue_id, note FROM dependencies ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        after, before,
        "apply must neither insert nor retire a dependencies row"
    );

    let rule_target: i32 = conn
        .query_one(
            "SELECT target_id FROM continuity_rules WHERE id=930001",
            &[],
        )
        .await
        .expect("seeded plan-owned rule survives")
        .get(0);
    assert_eq!(rule_target, 910204);
    let fresh_edges: i64 = conn
        .query_one(
            "SELECT count(*) FROM dependencies
             WHERE source_issue_id=910201 AND target_issue_id=910203",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        fresh_edges, 0,
        "apply must not compile a new checkpoint edge"
    );
    drop(conn);
}

#[tokio::test]
async fn strict_list_roll_eligibility_matches_the_canonical_reader_after_apply() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    // Discriminating fixture: the two issues live in separate threads, the
    // strict list below orders them against natural queue order (910201 in
    // queue position 1 precedes 910203 in queue position 2), and each issue
    // is its own thread's only/frontier issue. Ignoring the canonical list
    // constraints would therefore return both thread frontiers
    // ([910201, 910203]) instead of only the list head (910203), so the
    // assertions below cannot pass from natural thread order alone.
    conn.batch_execute(&format!(
        "UPDATE threads SET issues_remaining = 1 WHERE id = 910101;
         INSERT INTO threads
            (id, user_id, title, issues_remaining, queue_position, status,
             manual_creator_credits, is_test, is_blocked, queue_position_is_manual, created_at)
         VALUES (910102, {}, 'Second Saga', 1, 2, 'active',
                 '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (910203, 910102, '1', 'unread', NOW(), 1);
         INSERT INTO continuity_plans
            (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
         VALUES (920006, {}, 'Eligibility target', 'strict_sequential',
                 '[]'::json, '[]'::json, NOW(), NOW());",
        fixture.user_id, fixture.user_id
    ))
    .await
    .expect("seed eligibility fixture");
    drop(conn);

    let (status, list) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        "/api/v2/reading-lists",
        json!({
            "name": "Strict eligibility source",
            "mode": "strict",
            "issue_ids": [910203, 910201]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{list}");
    let list_id = list["id"].as_i64().unwrap();

    let (status, body) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        &format!("/api/v2/reading-lists/{list_id}/reading-plans/920006/applications"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let roll_ids = |body: &Value| -> Vec<i32> {
        body["issue_ids"]
            .as_array()
            .expect("roll issue_ids array")
            .iter()
            .map(|value| value.as_i64().unwrap() as i32)
            .collect()
    };
    let reader_available = |body: &Value| -> Vec<i32> {
        body["entries"]
            .as_array()
            .expect("reader entries array")
            .iter()
            .filter(|entry| entry["availability"] == json!("available"))
            .map(|entry| entry["issue_id"].as_i64().unwrap() as i32)
            .collect()
    };

    let (status, roll) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/roll/eligible-issue-ids",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    let (status, reader) = get(
        &fixture.state,
        &fixture.token,
        &format!("/api/v2/reading-lists/{list_id}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    // Only the strict-list head (910203, from the later queue thread) is
    // eligible; 910201 is blocked by the list despite being the frontier of
    // the earlier queue thread.
    assert_eq!(roll_ids(&roll), vec![910203], "{roll}");
    assert_eq!(
        roll_ids(&roll),
        reader_available(&reader),
        "Roll and the list reader must agree on the canonical frontier: {reader}"
    );

    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute("UPDATE issues SET status='read' WHERE id=910203", &[])
        .await
        .expect("mark first list issue read");
    drop(conn);

    let (status, roll) = get(
        &fixture.state,
        &fixture.token,
        "/api/v2/roll/eligible-issue-ids",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    let (status, reader) = get(
        &fixture.state,
        &fixture.token,
        &format!("/api/v2/reading-lists/{list_id}/reader"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(roll_ids(&roll), vec![910201], "{roll}");
    assert_eq!(
        roll_ids(&roll),
        reader_available(&reader),
        "strict order after the first issue is read must come from the canonical evaluator: {reader}"
    );
}
