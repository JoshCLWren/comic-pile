#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6288: global CBL adoption and per-reader participation projection.
//!
//! Two synthetic readers adopt the same source-backed and custom
//! definitions; each gets one independent participation mapped to their own
//! issues while a single canonical definition remains. Removing one
//! adoption leaves the definition and the other reader unchanged, and
//! adopting never marks issues read or unread, changes ratings, resets a
//! queue, or edits another reader's graph.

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
async fn two_readers_adopt_the_same_definitions_with_independent_participations() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "part-authority").await;
    let reader_b = register(&state, "part-reader-b").await;
    let reader_c = register(&state, "part-reader-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    // B adopts the source-backed definition: all three canonical entries
    // map onto B's own issues (one already read before adoption).
    let (status, b_adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{b_adopted}");
    assert_eq!(b_adopted["already_adopted"], false);
    assert_eq!(
        entry_issue_ids(&b_adopted["participation"]),
        vec![7201, 7202, 7203]
    );
    assert_eq!(
        b_adopted["my_unresolved_references"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let b_list_id = b_adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let b_adoption_id = b_adopted["adoption_id"].as_i64().unwrap();

    // C adopts the same definition: only the first entry maps (C has no
    // confirmed mapping for the other two), so two durable reader-specific
    // pending references are recorded instead of dropping entries.
    let (status, c_adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_c,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{c_adopted}");
    assert_eq!(entry_issue_ids(&c_adopted["participation"]), vec![7301]);
    let pending = c_adopted["my_unresolved_references"].as_array().unwrap();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0]["position"], 1);
    assert_eq!(pending[0]["external_issue_identity_id"], 8102);
    assert_eq!(pending[1]["position"], 2);
    let c_list_id = c_adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;

    // One canonical definition, two independent participations.
    let conn = state.pool.get().await.unwrap();
    let defs: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definitions WHERE id = $1",
            &[&SOURCE_DEF],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(defs, 1);
    let adoptions: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE definition_id = $1 AND custom_cbl_list_id IN ($2, $3)",
            &[&SOURCE_DEF, &b_list_id, &c_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoptions, 2);

    // Source provenance carried onto each participation's source link.
    let b_source_links: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_source_links \
             WHERE custom_cbl_list_id = $1 AND cbl_source_list_id = 9201 \
               AND source_revision_sha = 'rev-global' AND source_content_hash = 'hash-global'",
            &[&b_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_source_links, 1);

    // Re-adopting is idempotent: same participation, no duplicate adoption.
    let (status, b_again) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b_again}");
    assert_eq!(b_again["already_adopted"], true);
    assert_eq!(
        b_again["custom_cbl_list_id"].as_i64().unwrap(),
        i64::from(b_list_id)
    );
    assert_eq!(b_again["adoption_id"].as_i64().unwrap(), b_adoption_id);

    // The custom definition also adopts independently: its second entry has
    // no external identity, so B (not the authority) gets a pending
    // reference while the authority resolves it via their own issue.
    let (status, b_custom) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{CUSTOM_DEF}/adoptions"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{b_custom}");
    assert_eq!(
        entry_issue_ids(&b_custom["participation"]),
        vec![7201],
        "custom entry without a canonical identity cannot cross readers"
    );
    assert_eq!(
        b_custom["my_unresolved_references"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (status, a_detail) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{CUSTOM_DEF}"),
        &authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a_detail}");
    assert_eq!(a_detail["my_resolved_entry_count"], 2);

    // Adoption mutated no personal state of any reader.
    let b_read_row = conn
        .query_one(
            "SELECT status, read_at IS NOT NULL FROM issues WHERE id = 7201",
            &[],
        )
        .await
        .unwrap();
    let b_read: (String, bool) = (b_read_row.get(0), b_read_row.get(1));
    assert_eq!(b_read, ("read".to_string(), true));
    let b_unread: String = conn
        .query_one("SELECT status FROM issues WHERE id = 7202", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_unread, "unread");
    let b_rating: f64 = conn
        .query_one("SELECT last_rating FROM threads WHERE id = 6102", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_rating, 4.5);
    for (thread_id, expected_queue) in [(6101, 11), (6102, 22), (6103, 33)] {
        let queue: i32 = conn
            .query_one(
                "SELECT queue_position FROM threads WHERE id = $1",
                &[&thread_id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(queue, expected_queue, "thread {thread_id} queue untouched");
    }
    // The authority's participation was not rewritten by others' adoptions.
    let a_issue_ids: Vec<i32> = conn
        .query(
            "SELECT issue_id FROM custom_cbl_entries WHERE list_id = 9501 ORDER BY position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(a_issue_ids, vec![7101, 7102, 7103]);
}

#[tokio::test]
async fn removing_one_adoption_leaves_the_definition_and_other_reader_unchanged() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "part-remove-authority").await;
    let reader_b = register(&state, "part-remove-b").await;
    let reader_c = register(&state, "part-remove-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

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

    let (status, c_adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &reader_c,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{c_adopted}");
    let c_list_id = c_adopted["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let c_adoption_id = c_adopted["adoption_id"].as_i64().unwrap();

    let (status, before) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &reader_c,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{before}");
    let revision_before = before["revision"].as_str().unwrap().to_owned();

    // Another reader cannot remove B's adoption by guessing its id.
    let (status, stolen) = authed(
        &state,
        "DELETE",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}"),
        &reader_c,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{stolen}");

    // B removes only their own adoption.
    let (status, _) = authed(
        &state,
        "DELETE",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // B's participation and pending references are gone; a second removal
    // is a clean 404.
    let (status, _) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{b_list_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = authed(
        &state,
        "DELETE",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}"),
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Definition and C are byte-for-byte where they were.
    let conn = state.pool.get().await.unwrap();
    let b_adoptions: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE definition_id = $1 AND user_id = $2",
            &[&SOURCE_DEF, &reader_b.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(b_adoptions, 0);
    let b_pending: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_cbl_definition_unresolved_references WHERE custom_cbl_list_id = $1",
            &[&b_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        b_pending, 0,
        "reader-specific pending refs cascade with adoption"
    );

    let (status, after) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        &reader_c,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(
        after["revision"].as_str().unwrap(),
        revision_before,
        "removing an adoption must not revise the shared definition"
    );
    assert_eq!(
        after["my_custom_cbl_list_id"].as_i64().unwrap(),
        i64::from(c_list_id)
    );
    assert_eq!(after["my_adoption_id"].as_i64().unwrap(), c_adoption_id);
    assert_eq!(after["my_unresolved_reference_count"], 2);
    assert_eq!(after["entries"].as_array().unwrap().len(), 3);

    let (status, c_list) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{c_list_id}"),
        &reader_c,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{c_list}");
    assert_eq!(entry_issue_ids(&c_list), vec![7301]);
}

#[tokio::test]
async fn adopting_a_missing_definition_is_not_found_and_adoption_requires_auth() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "part-missing-authority").await;
    let reader_b = register(&state, "part-missing-b").await;
    let reader_c = register(&state, "part-missing-c").await;
    seed_world(&state, authority.id, reader_b.id, reader_c.id).await;

    let (status, body) = authed(
        &state,
        "POST",
        "/api/v2/globalCblDefinitions/999999/adoptions",
        &reader_b,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, ..) = send(
        &state,
        axum::http::Request::builder()
            .method("POST")
            .uri(format!(
                "/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"
            ))
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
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
            "/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}/reading-plans/920001/applications"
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
    assert_eq!(body["added_issue_ids"], serde_json::json!([7201, 7202, 7203]));
    assert_eq!(body["skipped_existing_issue_ids"], serde_json::json!([]));

    // Verify membership was created
    let conn = state.pool.get().await.unwrap();
    let members: Vec<i32> = conn
        .query(
            "SELECT issue_id FROM reading_plan_issues WHERE plan_id = 920001 ORDER BY display_position",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(members, vec![7201, 7202, 7203]);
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
    let source_path = format!("custom-cbl:{b_list_id}");

    // Create a plan that already has issue 7201 in another lane
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        r#"
        INSERT INTO continuity_plans
           (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
        VALUES (920002, $1, 'Cross-lane target', 'strict_sequential',
                '[{"id":"occ-7201","node_type":"issue","ref_id":7201,"lane_id":"other","position":0,"label":"Saga #1","is_checkpoint":false,"checkpoint_target_ref_id":null,"checkpoint_target_ref_ids":[],"convergence_gate":[],"source_paths":["custom-cbl:999999","reading-list:55"],"source_cbl_placements":[{"source_path":"custom-cbl:999999","position":0}],"source_explanation":"Added from custom CBL"}]}'::json,
                '[{"id":"custom-cbl","name":"Custom CBL","order":0},{"id":"other","name":"Other","order":1}]'::json,
                NOW(), NOW());
        INSERT INTO reading_plan_issues
           (plan_id, occurrence_id, issue_id, lane_id, display_position, label, is_checkpoint)
        VALUES (920002, 'occ-7201', 7201, 'other', 0, 'Saga #1', false);
        "#,
        &[&reader_b.id],
    )
    .await
    .unwrap();
    drop(conn);

    // Apply B's participation to the plan targeting the custom-cbl lane
    let (status, body) = authed(
        &state,
        "POST",
        &format!(
            "/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}/reading-plans/920002/applications"
        ),
        &reader_b,
        Some(serde_json::json!({"lane_id": "custom-cbl"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added_issue_ids"], serde_json::json!([7202, 7203]));
    assert_eq!(body["skipped_existing_issue_ids"], serde_json::json!([7201]));

    // Verify cross-lane issue was not duplicated
    let nodes = body["nodes"].as_array().unwrap();
    let cross_lane: Vec<_> = nodes
        .iter()
        .filter(|node| node["ref_id"] == serde_json::json!(7201))
        .collect();
    assert_eq!(cross_lane.len(), 1, "cross-lane source issue must not be duplicated");
    assert_eq!(cross_lane[0]["lane_id"], serde_json::json!("other"));
    assert!(cross_lane[0]["source_paths"]
        .as_array()
        .is_some_and(|paths| paths.iter().any(|p| p.as_str() == Some(source_path.as_str()))),
        "cross-lane node provenance must stay untouched");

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
            "/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}/reading-plans/920003/applications"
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
                "/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions/{b_adoption_id}/reading-plans/920004/applications"
            ))
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
