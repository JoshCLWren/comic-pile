#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6290: global CBL participation applied to continuity plans.
//!
//! Tests for applying a global CBL definition participation to a reading plan.
//! Verifies that issues are merged correctly, cross-lane issues are preserved,
//! stale versions are rejected, and authentication is required.

#[allow(dead_code)]
mod global_cbl_common;

use axum::http::StatusCode;
use comicpile_roll_service::{config::Config, test_support, AppState};
use global_cbl_common::*;
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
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
    (state, guard)
}

#[tokio::test]
async fn apply_global_cbl_participation_to_reading_plan() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "apply-authority").await;
    let reader_b = register(&state, "apply-reader-b").await;
    let reader_c = register(&state, "apply-reader-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    // Reader B adopts the source-backed definition
    let (status, b_adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{b_adopted}");
    let b_list_id = b_adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let b_adoption_id = b_adopted["adoption_id"].as_i64().unwrap();

    // Create a continuity plan for reader B
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
         VALUES (920001, $1, 'Apply target', 'strict_sequential',
                 '[]'::json, '[{\"id\":\"custom-cbl\",\"name\":\"Custom CBL\",\"order\":0}]'::json,
                 NOW(), NOW())",
        &[&reader_b.id],
    )
    .await
    .unwrap();
    drop(conn);

    // Apply B's participation to the plan
    let (status, body) = authed(
        &state,
        "POST",
        &format!(
            "/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}/readingPlans/920001/applications"
        ),
        &reader_b,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["definition_id"], SOURCE_DEF);
    assert_eq!(body["adoption_id"], b_adoption_id);
    assert_eq!(body["custom_cbl_list_id"], b_list_id);
    assert_eq!(body["plan_id"], 920001);
    assert_eq!(
        body["added_issue_ids"],
        serde_json::json!([7201, 7202, 7203])
    );
    assert_eq!(body["skipped_existing_issue_ids"], serde_json::json!([]));

    // Legacy reading_plan_issues is no longer maintained; verify the plan's
    // nodes_json carries the applied issues instead.
    let conn = state.pool.get().await.unwrap();
    let nodes_text: String = conn
        .query_one(
            "SELECT nodes_json::text FROM continuity_plans WHERE id = 920001",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let nodes: serde_json::Value = serde_json::from_str(&nodes_text).unwrap();
    let issue_ids: Vec<i32> = nodes
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n.get("ref_id").and_then(|v| v.as_i64()).map(|x| x as i32))
        .collect();
    assert_eq!(issue_ids, vec![7201, 7202, 7203]);
    drop(conn);
}

#[tokio::test]
async fn apply_global_cbl_participation_preserves_cross_lane_issues() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "apply-cross-authority").await;
    let reader_b = register(&state, "apply-cross-reader-b").await;
    seed_world(&state, authority.id, reader_b.id, authority.id).await;

    // Reader B adopts the source-backed definition
    let (status, b_adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{b_adopted}");
    let b_list_id = b_adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let b_adoption_id = b_adopted["adoption_id"].as_i64().unwrap();

    // Create a plan that already has issue 7201 in another lane
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        r#"
        INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
        VALUES (920002, $1, 'Cross-lane target', 'strict_sequential',
                '[
                  {"id":"occ-7201","node_type":"issue","ref_id":7201,"lane_id":"other","position":0,"label":"Saga #1","is_checkpoint":false,"checkpoint_target_ref_id":null,"checkpoint_target_ref_ids":[],"convergence_gate":[],"source_paths":["custom-cbl:999999","reading-list:55"],"source_cbl_placements":[{"source_path":"custom-cbl:999999","position":0}],"source_explanation":"Added from custom CBL"}
                ]'::json, '[
                  {"id":"other","name":"Other","order":0},
                  {"id":"custom-cbl","name":"Custom CBL","order":1}
                ]'::json,
                NOW(), NOW())
        "#,
        &[&reader_b.id],
    )
    .await
    .unwrap();
    conn.execute(
        r#"
        INSERT INTO reading_plan_issues
           (plan_id, occurrence_id, issue_id, lane_id, display_position, label, is_checkpoint)
        VALUES (920002, 'occ-7201', 7201, 'other', 0, 'Saga #1', false);
        "#,
        &[],
    )
    .await
    .unwrap();
    drop(conn);

    // Apply B's participation to the plan targeting the custom-cbl lane
    let (status, body) = authed(
        &state,
        "POST",
        &format!(
            "/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}/readingPlans/920002/applications"
        ),
        &reader_b,
        Some(serde_json::json!({"lane_id": "custom-cbl"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added_issue_ids"], serde_json::json!([7202, 7203]));
    assert_eq!(
        body["skipped_existing_issue_ids"],
        serde_json::json!([7201])
    );

    // Verify cross-lane issue was not duplicated
    let nodes = body["nodes"].as_array().unwrap();
    let cross_lane: Vec<_> = nodes
        .iter()
        .filter(|node| node["ref_id"] == serde_json::json!(7201))
        .collect();
    assert_eq!(
        cross_lane.len(),
        1,
        "cross-lane source issue must not be duplicated"
    );
    assert_eq!(cross_lane[0]["lane_id"], serde_json::json!("other"));
    // Cross-lane nodes keep their original source_paths and source_cbl_placements;
    // they do not gain the participation's source path.
    let original_source_paths: Vec<_> = cross_lane[0]["source_paths"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|p| p.as_str()).collect())
        .unwrap_or_default();
    assert!(
        original_source_paths.contains(&"custom-cbl:999999"),
        "cross-lane node keeps its original source_paths"
    );
    // The participation's source path (custom-cbl:{b_list_id}) should NOT be added
    let participation_source = format!("custom-cbl:{}", b_list_id);
    assert!(
        !original_source_paths.contains(&participation_source.as_str()),
        "cross-lane node does not gain participation source path"
    );

    // Verify membership keeps exactly one row for the cross-lane issue
    let conn = state.pool.get().await.unwrap();
    let rows = conn
        .query(
            "SELECT lane_id FROM reading_plan_issues WHERE plan_id = 920002 AND issue_id = 7201",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "membership keeps exactly one row");
    assert_eq!(rows[0].get::<_, String>(0), "other");
    drop(conn);
}

#[tokio::test]
async fn apply_global_cbl_participation_rejects_stale_plan_version() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "apply-stale-authority").await;
    let reader_b = register(&state, "apply-stale-reader-b").await;
    seed_world(&state, authority.id, reader_b.id, authority.id).await;

    // Reader B adopts the source-backed definition
    let (status, b_adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{b_adopted}");
    let b_adoption_id = b_adopted["adoption_id"].as_i64().unwrap();

    // Create a continuity plan
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
         VALUES (920003, $1, 'Stale target', 'strict_sequential',
                 '[]'::json, '[{\"id\":\"custom-cbl\",\"name\":\"Custom CBL\",\"order\":0}]'::json,
                 NOW(), NOW())",
        &[&reader_b.id],
    )
    .await
    .unwrap();
    drop(conn);

    // Apply with stale expected_updated_at
    let (status, body) = authed(
        &state,
        "POST",
        &format!(
            "/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}/readingPlans/920003/applications"
        ),
        &reader_b,
        Some(serde_json::json!({"expected_updated_at": "2000-01-01T00:00:00Z"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.to_string().contains("plan_version_conflict"));
}

#[tokio::test]
async fn apply_global_cbl_participation_requires_auth() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "apply-auth-authority").await;
    let reader_b = register(&state, "apply-auth-reader-b").await;
    seed_world(&state, authority.id, reader_b.id, authority.id).await;

    let (status, b_adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{b_adopted}");
    let b_adoption_id = b_adopted["adoption_id"].as_i64().unwrap();

    // Create a continuity plan
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
         VALUES (920004, $1, 'Auth target', 'strict_sequential',
                 '[]'::json, '[{\"id\":\"custom-cbl\",\"name\":\"Custom CBL\",\"order\":0}]'::json,
                 NOW(), NOW())",
        &[&reader_b.id],
    )
    .await
    .unwrap();
    drop(conn);

    // Unauthenticated request should fail
    let (status, _, _) = send(
        &state,
        axum::http::Request::builder()
            .method("POST")
            .uri(format!(
                "/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}/readingPlans/920004/applications"
            ))
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
