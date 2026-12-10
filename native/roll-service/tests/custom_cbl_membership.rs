#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Native HTTP regressions for applying a Custom CBL source to a continuity
//! plan: membership overlay behavior (cross-lane dedupe, authoritative
//! preserved membership, canonical list authority).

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
    let username = format!("custom-cbl-membership-{suffix}");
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
        .body(Body::from(format!(
            r#"{{"username":"{username}","email":"{username}@example.com","password":"correct-horse-battery"}}"#
        )))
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
        .filter_map(|v| v.to_str().ok())
        .find_map(|v| v.strip_prefix("csrf_token="))
        .and_then(|v| v.split(';').next())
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
         VALUES (910101, {user_id}, 'Saga', 1, 1, 'active',
                 '[]'::json, false, false, false, NOW());
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (910201, 910101, '7', 'unread', NOW(), 1);"
    ))
    .await
    .expect("seed fixture");
    drop(conn);

    Fixture {
        state,
        token,
        csrf,
        user_id,
        _guard: guard,
    }
}

async fn scalar_i64(
    conn: &tokio_postgres::Client,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> i64 {
    conn.query_one(sql, params).await.unwrap().get(0)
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
async fn apply_rebuilds_membership_without_compiling_rules() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (910203, 910101, '8', 'unread', NOW(), 2)",
        &[],
    )
    .await
    .expect("seed second issue in owned thread");
    conn.execute(
        "INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
         VALUES (920001, $1, 'Apply target', 'strict_sequential', '[]'::json, '[]'::json, NOW(), NOW())",
        &[&fixture.user_id],
    )
    .await
    .expect("seed owned continuity plan");
    drop(conn);

    let (status, list) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        "/api/v2/reading-lists",
        json!({
            "name": "Apply source",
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
        &format!("/api/v2/reading-lists/{list_id}/reading-plans/920001/applications"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added_issue_ids"], json!([910201, 910203]));

    let conn = fixture.state.pool.get().await.unwrap();
    // reading_plan_issues is no longer maintained (legacy table).
    let members = scalar_i64(
        &conn,
        "SELECT COUNT(*) FROM reading_plan_issues WHERE plan_id=920001",
        &[],
    )
    .await;
    assert_eq!(
        members, 0,
        "reading_plan_issues must be empty (legacy table no longer maintained)"
    );
    // Verify plan's nodes_json has the merged issues.
    let nodes_json: Value = conn
        .query_one(
            "SELECT nodes_json FROM continuity_plans WHERE id = 920001",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let issue_nodes: Vec<&Value> = nodes_json
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["node_type"] == "issue")
        .collect();
    assert_eq!(
        issue_nodes.len(),
        2,
        "plan nodes_json must have 2 issue nodes: {nodes_json}"
    );

    let rules = scalar_i64(
        &conn,
        "SELECT count(*) FROM continuity_rules
             WHERE user_id=$1 AND note='continuity-plan:920001'",
        &[&fixture.user_id],
    )
    .await;
    assert_eq!(
        rules, 0,
        "apply must not compile plan-owned continuity rules"
    );
    let dependencies = scalar_i64(
        &conn,
        "SELECT count(*) FROM dependencies
             WHERE source_issue_id=910201 AND target_issue_id=910203",
        &[],
    )
    .await;
    assert_eq!(
        dependencies, 0,
        "apply must not materialize checkpoint rules as canonical edges"
    );
    drop(conn);
}

#[tokio::test]
async fn apply_preserves_authoritative_plan_membership() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (910203, 910101, '8', 'unread', NOW(), 2),
               (910204, 910101, '9', 'unread', NOW(), 3);

        INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
        VALUES (920002, {}, 'Apply membership target', 'strict_sequential',
                '[{{"id":"authoritative-910204","node_type":"issue","ref_id":910204,"lane_id":"custom-cbl","position":0,"label":"Authoritative"}}]'::json,
                '[{{"id":"custom-cbl","name":"Custom CBL","order":0}}]'::json,
                NOW(), NOW());
        "#,
        fixture.user_id
    ))
    .await
    .expect("seed plan with authoritative membership in nodes_json");
    drop(conn);

    let (status, list) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        "/api/v2/reading-lists",
        json!({
            "name": "Apply membership source",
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
        &format!("/api/v2/reading-lists/{list_id}/reading-plans/920002/applications"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added_issue_ids"], json!([910201, 910203]));
    assert!(
        body["nodes"]
            .as_array()
            .is_some_and(|nodes| nodes.iter().any(|node| node["ref_id"] == json!(910204))),
        "authoritative member must survive into the merged plan: {body}"
    );

    let conn = fixture.state.pool.get().await.unwrap();
    // reading_plan_issues is no longer maintained (legacy table).
    let members = scalar_i64(
        &conn,
        "SELECT COUNT(*) FROM reading_plan_issues WHERE plan_id=920002",
        &[],
    )
    .await;
    assert_eq!(
        members, 0,
        "reading_plan_issues must be empty (legacy table no longer maintained)"
    );
    // Verify plan's nodes_json has the merged issues (authoritative member preserved).
    let nodes_json: Value = conn
        .query_one(
            "SELECT nodes_json FROM continuity_plans WHERE id = 920002",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let issue_nodes: Vec<&Value> = nodes_json
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["node_type"] == "issue")
        .collect();
    assert_eq!(
        issue_nodes.len(),
        3,
        "plan nodes_json must have 3 issue nodes (authoritative + new): {nodes_json}"
    );
    let ref_ids: std::collections::HashSet<i64> = issue_nodes
        .iter()
        .filter_map(|n| n["ref_id"].as_i64())
        .collect();
    assert!(
        ref_ids.contains(&910204),
        "authoritative member must be preserved"
    );
    assert!(ref_ids.contains(&910201), "new issue must be added");
    assert!(ref_ids.contains(&910203), "new issue must be added");
    drop(conn);
}

#[tokio::test]
async fn apply_does_not_duplicate_cross_lane_source_issues() {
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (910203, 910101, '8', 'unread', NOW(), 2)",
        &[],
    )
    .await
    .expect("seed second issue in owned thread");
    drop(conn);

    let (status, list) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        "/api/v2/reading-lists",
        json!({
            "name": "Cross-lane source",
            "mode": "strict",
            "issue_ids": [910201, 910203]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{list}");
    let list_id = list["id"].as_i64().unwrap();
    let source_path = format!("custom-cbl:{list_id}");

    // Plan 920003 already holds issue 910201 in another lane, carrying
    // provenance from this same CBL.
    let conn = fixture.state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
         VALUES (920003, {user_id}, 'Cross-lane target', 'strict_sequential',
                 '[{{"id":"occ-910201","node_type":"issue","ref_id":910201,"lane_id":"other","position":0,"label":"Saga #7","is_checkpoint":false,"checkpoint_target_ref_id":null,"checkpoint_target_ref_ids":[],"convergence_gate":[],"source_paths":["{source_path}","reading-list:55"],"source_cbl_placements":[{{"source_path":"{source_path}","position":0}}],"source_explanation":"Added from custom CBL ''Cross-lane source''."}}]'::json,
                 '[{{"id":"custom-cbl","name":"Custom CBL","order":0}},
                   {{"id":"other","name":"Other","order":1}}]'::json,
                 NOW(), NOW());
        "#,
        user_id = fixture.user_id,
    ))
    .await
    .expect("seed plan with a cross-lane source issue");
    drop(conn);

    let (status, body) = post(
        &fixture.state,
        &fixture.token,
        &fixture.csrf,
        &format!("/api/v2/reading-lists/{list_id}/reading-plans/920003/applications"),
        json!({"lane_id": "custom-cbl"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added_issue_ids"], json!([910203]));
    assert_eq!(body["skipped_existing_issue_ids"], json!([910201]));

    let nodes = body["nodes"].as_array().expect("nodes array");
    let cross_lane: Vec<&Value> = nodes
        .iter()
        .filter(|node| node["ref_id"] == json!(910201))
        .collect();
    assert_eq!(
        cross_lane.len(),
        1,
        "cross-lane source issue must not be duplicated into the target lane: {body}"
    );
    assert_eq!(cross_lane[0]["lane_id"], json!("other"));
    assert!(
        cross_lane[0]["source_paths"]
            .as_array()
            .is_some_and(|paths| paths
                .iter()
                .any(|p| p.as_str() == Some(source_path.as_str()))),
        "cross-lane node provenance must stay untouched: {body}"
    );
    assert_eq!(
        cross_lane[0]["source_explanation"],
        json!("Added from custom CBL 'Cross-lane source'.")
    );
    assert!(
        nodes
            .iter()
            .any(|node| node["ref_id"] == json!(910203) && node["lane_id"] == json!("custom-cbl")),
        "the new source issue lands in the target lane: {body}"
    );

    let conn = fixture.state.pool.get().await.unwrap();
    // reading_plan_issues is no longer maintained (legacy table).
    let rows = scalar_i64(
        &conn,
        "SELECT COUNT(*) FROM reading_plan_issues WHERE plan_id=920003",
        &[],
    )
    .await;
    assert_eq!(
        rows, 0,
        "reading_plan_issues must be empty (legacy table no longer maintained)"
    );
    // Verify plan's nodes_json has the correct issues (cross-lane not duplicated).
    let nodes_json: Value = conn
        .query_one(
            "SELECT nodes_json FROM continuity_plans WHERE id = 920003",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let issue_nodes: Vec<&Value> = nodes_json
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["node_type"] == "issue")
        .collect::<Vec<_>>();
    assert_eq!(
        issue_nodes.len(),
        2,
        "plan nodes_json must have 2 issue nodes: {nodes_json}"
    );
    let ref_ids: std::collections::HashSet<i64> = issue_nodes
        .iter()
        .filter_map(|n| n["ref_id"].as_i64())
        .collect();
    assert!(
        ref_ids.contains(&910201),
        "cross-lane issue must be in plan nodes"
    );
    assert!(ref_ids.contains(&910203), "new issue must be in plan nodes");
    // Verify cross-lane issue is in the "other" lane, not duplicated in "custom-cbl" lane.
    let cross_lane: Vec<&Value> = issue_nodes
        .iter()
        .copied()
        .filter(|n| n["ref_id"] == json!(910201))
        .collect::<Vec<_>>();
    assert_eq!(
        cross_lane.len(),
        1,
        "cross-lane issue must not be duplicated: {body}"
    );
    assert_eq!(cross_lane[0]["lane_id"], json!("other"));
    // Verify new issue is in the target lane.
    let target_lane: Vec<&Value> = issue_nodes
        .iter()
        .copied()
        .filter(|n| n["ref_id"] == json!(910203))
        .collect::<Vec<_>>();
    assert_eq!(
        target_lane.len(),
        1,
        "new issue must be in target lane: {body}"
    );
    assert_eq!(target_lane[0]["lane_id"], json!("custom-cbl"));
    drop(conn);
}
