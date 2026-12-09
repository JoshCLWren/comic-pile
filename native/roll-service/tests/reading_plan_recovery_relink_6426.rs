#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6426: an ambiguous Plan with more than one linked Reading
//! List is resolved by an explicit owner relink decision. The losing sources
//! are retired to history while Plan membership, events and ratings survive.

#[allow(dead_code)]
mod reading_plan_test_support;
use reading_plan_test_support::{
    mark_read_and_rate, register, seed_list, seed_plan, seed_thread, send,
};

use axum::http::StatusCode;
use comicpile_roll_service::{test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

/// Seed a Plan whose authority is ambiguous because two owned lists are linked.
async fn seed_ambiguous_plan(
    state: &Arc<AppState>,
    owner: i32,
    linked_lists: &[i32],
    retained_issue: i32,
) -> i32 {
    let conn = state.pool.get().await.unwrap();
    let plan: i32 = conn
        .query_one(
            "INSERT INTO continuity_plans
               (user_id,name,ordering_mode,nodes_json,lanes_json,created_at,updated_at)
             VALUES ($1,'Ambiguous Recovery Plan','strict_sequential',
                     '[]'::json,'[]'::json,NOW(),NOW())
             RETURNING id",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO reading_plan_issues
           (plan_id,occurrence_id,issue_id,lane_id,display_position,label,is_checkpoint)
         VALUES ($1,'issue-retained',$2,'main',1,'Retained issue',false)",
        &[&plan, &retained_issue],
    )
    .await
    .unwrap();
    for list_id in linked_lists {
        conn.execute(
            "INSERT INTO reading_plan_sources
               (plan_id,raw_source_path,custom_cbl_list_id,recorded_at)
             VALUES ($1,$2,$3,NOW())",
            &[&plan, &format!("custom-cbl:{list_id}"), list_id],
        )
        .await
        .unwrap();
    }
    plan
}

async fn plan_row(state: &Arc<AppState>, plan_id: i32) -> String {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "SELECT row_to_json(p)::text FROM continuity_plans p WHERE p.id=$1",
        &[&plan_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn membership_rows(state: &Arc<AppState>, plan_id: i32) -> Vec<String> {
    let conn = state.pool.get().await.unwrap();
    conn.query(
        "SELECT row_to_json(r)::text FROM reading_plan_issues r
         WHERE r.plan_id=$1 ORDER BY r.occurrence_id",
        &[&plan_id],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| row.get(0))
    .collect()
}

async fn event_rows(state: &Arc<AppState>, owner: i32) -> Vec<String> {
    let conn = state.pool.get().await.unwrap();
    conn.query(
        "SELECT row_to_json(e)::text FROM events e WHERE e.user_id=$1 ORDER BY e.id",
        &[&owner],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| row.get(0))
    .collect()
}

async fn event_ratings(state: &Arc<AppState>, owner: i32) -> Vec<Option<f64>> {
    let conn = state.pool.get().await.unwrap();
    conn.query(
        "SELECT rating FROM events WHERE user_id=$1 ORDER BY id",
        &[&owner],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| row.get(0))
    .collect()
}

async fn issue_row(state: &Arc<AppState>, issue_id: i32) -> String {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "SELECT row_to_json(i)::text FROM issues i WHERE i.id=$1",
        &[&issue_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn source_rows(state: &Arc<AppState>, plan_id: i32) -> Vec<(Option<i32>, String)> {
    let conn = state.pool.get().await.unwrap();
    conn.query(
        "SELECT custom_cbl_list_id, raw_source_path FROM reading_plan_sources
         WHERE plan_id=$1 ORDER BY id",
        &[&plan_id],
    )
    .await
    .unwrap()
    .iter()
    .map(|row| (row.get(0), row.get(1)))
    .collect()
}

fn non_null_authorities(sources: &[(Option<i32>, String)]) -> Vec<i32> {
    sources.iter().filter_map(|(id, _)| *id).collect()
}

#[tokio::test]
async fn ambiguous_plan_relink_chooses_linked_authority_and_preserves_history() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "relink-ambiguous").await;
    let auth = (token.as_str(), csrf.as_str());
    let (foreign_token, foreign_csrf, foreign_owner) =
        register(&state, "relink-ambiguous-foreign").await;
    let foreign_auth = (foreign_token.as_str(), foreign_csrf.as_str());

    let (_superman, su) = seed_thread(&state, owner, "Superman", 1, &["1", "2", "3", "4"]).await;
    let list_a = seed_list(&state, owner, "Linked A", "strict", &[su["1"], su["2"]]).await;
    let list_b = seed_list(&state, owner, "Linked B", "strict", &[su["3"], su["4"]]).await;
    let foreign_list = seed_list(&state, foreign_owner, "Foreign List", "strict", &[]).await;

    let plan = seed_ambiguous_plan(&state, owner, &[list_a, list_b], su["1"]).await;
    mark_read_and_rate(&state, owner, su["1"], Some(4.5)).await;

    let plan_before = plan_row(&state, plan).await;
    let membership_before = membership_rows(&state, plan).await;
    let events_before = event_rows(&state, owner).await;
    let ratings_before = event_ratings(&state, owner).await;
    let issue_before = issue_row(&state, su["1"]).await;
    assert!(!membership_before.is_empty());
    assert!(ratings_before.contains(&Some(4.5)), "{ratings_before:?}");

    let endpoint = format!("/api/v2/continuity-plans/{plan}/recovery");
    let (status, preview) = send(&state, auth, "GET", &endpoint, None).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["status"], "ambiguous", "{preview}");
    assert_eq!(preview["linked_list_id"], Value::Null, "{preview}");
    let linked_ids: Vec<i32> = preview["linked_lists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["list_id"].as_i64().unwrap() as i32)
        .collect();
    assert_eq!(linked_ids.len(), 2, "{preview}");
    assert!(linked_ids.contains(&list_a));
    assert!(linked_ids.contains(&list_b));

    let candidate_b = preview["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| candidate["list_id"] == json!(list_b))
        .unwrap();
    let request = json!({
        "list_id": list_b,
        "expected_plan_updated_at": preview["plan_updated_at"],
        "expected_list_updated_at": candidate_b["list_updated_at"],
        "confirm": true,
    });
    let (status, relinked) = send(&state, auth, "POST", &endpoint, Some(request.clone())).await;
    assert_eq!(status, StatusCode::OK, "{relinked}");
    assert_eq!(relinked["status"], "relinked", "{relinked}");
    assert_eq!(relinked["list_id"], json!(list_b), "{relinked}");

    // Exactly one authority remains, and A's raw path survives as history.
    let sources = source_rows(&state, plan).await;
    assert_eq!(
        non_null_authorities(&sources),
        vec![list_b],
        "exactly one non-null authority must remain: {sources:?}"
    );
    assert!(
        sources
            .iter()
            .any(|(id, path)| id.is_none() && path == &format!("custom-cbl:{list_a}")),
        "the losing list's raw source path must remain as history: {sources:?}"
    );

    let (status, reader) = send(
        &state,
        auth,
        "GET",
        &format!("/api/v2/continuity-plans/{plan}/reader"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["reading_list_id"], json!(list_b), "{reader}");
    assert_eq!(
        reader["progress"]["total_issues"],
        json!(2),
        "the reader must follow the chosen list: {reader}"
    );

    // A replay of the same decision is idempotent and changes no rows.
    let (status, replay) = send(&state, auth, "POST", &endpoint, Some(request)).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["status"], "already_linked", "{replay}");
    assert_eq!(source_rows(&state, plan).await, sources);

    // A foreign-owned list is rejected before any write.
    let foreign_list_updated_at: String = {
        let conn = state.pool.get().await.unwrap();
        conn.query_one(
            "SELECT updated_at::text FROM custom_cbl_lists WHERE id=$1",
            &[&foreign_list],
        )
        .await
        .unwrap()
        .get(0)
    };
    let foreign_request = json!({
        "list_id": foreign_list,
        "expected_plan_updated_at": preview["plan_updated_at"],
        "expected_list_updated_at": foreign_list_updated_at,
        "confirm": true,
    });
    let (status, refused) = send(&state, auth, "POST", &endpoint, Some(foreign_request)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{refused}");
    // Another owner cannot relink this Plan either.
    let (status, cross_owner) = send(
        &state,
        foreign_auth,
        "POST",
        &endpoint,
        Some(json!({
            "list_id": list_b,
            "expected_plan_updated_at": preview["plan_updated_at"],
            "expected_list_updated_at": candidate_b["list_updated_at"],
            "confirm": true,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{cross_owner}");
    assert_eq!(
        source_rows(&state, plan).await,
        sources,
        "foreign attempts must not write provenance"
    );

    // Plan snapshot, membership, events and ratings are untouched.
    assert_eq!(plan_row(&state, plan).await, plan_before);
    assert_eq!(membership_rows(&state, plan).await, membership_before);
    assert_eq!(event_rows(&state, owner).await, events_before);
    assert_eq!(event_ratings(&state, owner).await, ratings_before);
    assert_eq!(issue_row(&state, su["1"]).await, issue_before);
}

#[tokio::test]
async fn ambiguous_plan_relink_chooses_other_owned_candidate_and_checks_tokens() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "relink-candidate").await;
    let auth = (token.as_str(), csrf.as_str());

    let (_superman, su) = seed_thread(&state, owner, "Superman", 1, &["1", "2", "3"]).await;
    let list_a = seed_list(&state, owner, "Linked A", "strict", &[su["1"]]).await;
    let list_b = seed_list(&state, owner, "Linked B", "strict", &[su["2"]]).await;
    let list_c = seed_list(&state, owner, "Other Candidate", "strict", &[su["3"]]).await;

    let plan = seed_ambiguous_plan(&state, owner, &[list_a, list_b], su["1"]).await;
    let plan_before = plan_row(&state, plan).await;
    let membership_before = membership_rows(&state, plan).await;
    let events_before = event_rows(&state, owner).await;

    let endpoint = format!("/api/v2/continuity-plans/{plan}/recovery");
    let (status, preview) = send(&state, auth, "GET", &endpoint, None).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["status"], "ambiguous", "{preview}");
    let candidate_c = preview["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| candidate["list_id"] == json!(list_c))
        .unwrap();
    assert_eq!(candidate_c["is_linked"], json!(false));

    // Both optimistic tokens are checked before any authority write.
    let stale_plan = json!({
        "list_id": list_c,
        "expected_plan_updated_at": "1999-01-01T00:00:00Z",
        "expected_list_updated_at": candidate_c["list_updated_at"],
        "confirm": true,
    });
    let (status, stale) = send(&state, auth, "POST", &endpoint, Some(stale_plan)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
    let stale_list = json!({
        "list_id": list_c,
        "expected_plan_updated_at": preview["plan_updated_at"],
        "expected_list_updated_at": "1999-01-01T00:00:00Z",
        "confirm": true,
    });
    let (status, stale) = send(&state, auth, "POST", &endpoint, Some(stale_list)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
    assert_eq!(
        non_null_authorities(&source_rows(&state, plan).await),
        vec![list_a, list_b],
        "stale tokens must not retire or add authorities"
    );

    let request = json!({
        "list_id": list_c,
        "expected_plan_updated_at": preview["plan_updated_at"],
        "expected_list_updated_at": candidate_c["list_updated_at"],
        "confirm": true,
    });
    let (status, relinked) = send(&state, auth, "POST", &endpoint, Some(request.clone())).await;
    assert_eq!(status, StatusCode::OK, "{relinked}");
    assert_eq!(relinked["status"], "relinked", "{relinked}");
    assert_eq!(relinked["list_id"], json!(list_c), "{relinked}");

    let sources = source_rows(&state, plan).await;
    assert_eq!(
        non_null_authorities(&sources),
        vec![list_c],
        "the newly chosen candidate must be the only authority: {sources:?}"
    );
    assert_eq!(
        sources.len(),
        3,
        "retired sources stay as history: {sources:?}"
    );

    let (status, reader) = send(
        &state,
        auth,
        "GET",
        &format!("/api/v2/continuity-plans/{plan}/reader"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["reading_list_id"], json!(list_c), "{reader}");
    assert_eq!(reader["progress"]["total_issues"], json!(1), "{reader}");

    let (status, replay) = send(&state, auth, "POST", &endpoint, Some(request)).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["status"], "already_linked", "{replay}");
    assert_eq!(source_rows(&state, plan).await, sources);

    assert_eq!(plan_row(&state, plan).await, plan_before);
    assert_eq!(membership_rows(&state, plan).await, membership_before);
    assert_eq!(event_rows(&state, owner).await, events_before);
}

/// #6556: the chosen list may be linked only through a source row keeping its
/// original CBL path. Relinking it must still leave exactly one authority
/// (that list), add its canonical `custom-cbl:<id>` row, and let the reader
/// resolve it; replaying the decision is then a no-op.
#[tokio::test]
async fn ambiguous_relink_via_noncanonical_row_gains_canonical_link_6556() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "relink-noncanonical").await;
    let auth = (token.as_str(), csrf.as_str());
    let (_superman, su) = seed_thread(&state, owner, "Superman", 1, &["1", "2", "3"]).await;
    let list_a = seed_list(&state, owner, "Linked A", "strict", &[su["1"]]).await;
    let list_b = seed_list(&state, owner, "Linked B", "strict", &[su["2"], su["3"]]).await;
    let plan = seed_ambiguous_plan(&state, owner, &[list_a, list_b], su["1"]).await;
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE reading_plan_sources SET raw_source_path='DC/Absolute Universe.cbl'
         WHERE plan_id=$1 AND custom_cbl_list_id=$2",
        &[&plan, &list_b],
    )
    .await
    .unwrap();
    drop(conn);

    let endpoint = format!("/api/v2/continuity-plans/{plan}/recovery");
    let (status, preview) = send(&state, auth, "GET", &endpoint, None).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["status"], "ambiguous", "{preview}");
    let candidate_b = preview["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| candidate["list_id"] == json!(list_b))
        .unwrap();
    let request = json!({
        "list_id": list_b,
        "expected_plan_updated_at": preview["plan_updated_at"],
        "expected_list_updated_at": candidate_b["list_updated_at"],
        "confirm": true,
    });
    let (status, relinked) = send(&state, auth, "POST", &endpoint, Some(request.clone())).await;
    assert_eq!(status, StatusCode::OK, "{relinked}");
    assert_eq!(relinked["status"], "relinked", "{relinked}");

    let sources = source_rows(&state, plan).await;
    let authorities: std::collections::BTreeSet<i32> =
        sources.iter().filter_map(|(id, _)| *id).collect();
    assert_eq!(
        authorities,
        std::collections::BTreeSet::from([list_b]),
        "{sources:?}"
    );
    assert!(
        sources
            .iter()
            .any(|(id, path)| *id == Some(list_b) && path == &format!("custom-cbl:{list_b}")),
        "canonical row for the chosen list must exist: {sources:?}"
    );
    assert!(
        sources
            .iter()
            .any(|(id, path)| id.is_none() && path == &format!("custom-cbl:{list_a}")),
        "losing list stays as history with no FK: {sources:?}"
    );

    let (status, reader) = send(
        &state,
        auth,
        "GET",
        &format!("/api/v2/continuity-plans/{plan}/reader"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["reading_list_id"], json!(list_b), "{reader}");
    assert_eq!(reader["progress"]["total_issues"], json!(2), "{reader}");

    let (status, replay) = send(&state, auth, "POST", &endpoint, Some(request)).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["status"], "already_linked", "{replay}");
    assert_eq!(source_rows(&state, plan).await, sources);
}

/// #6556: a Plan already relinked through a non-canonical source row (no
/// `custom-cbl:<id>` row at all) still resolves in the reader via its FK:
/// `reading_list_id` is set and that source carries the list's display name.
#[tokio::test]
async fn reader_resolves_single_noncanonical_link_6556() {
    let (state, _db) = database().await;
    let (token, csrf, owner) = register(&state, "reader-noncanonical").await;
    let auth = (token.as_str(), csrf.as_str());
    let (_superman, su) = seed_thread(&state, owner, "Superman", 1, &["1", "2"]).await;
    let list = seed_list(
        &state,
        owner,
        "Absolute Universe",
        "strict",
        &[su["1"], su["2"]],
    )
    .await;
    let plan = seed_plan(&state, owner, "Noncanonical Plan", list).await;

    let (status, reader) = send(
        &state,
        auth,
        "GET",
        &format!("/api/v2/continuity-plans/{plan}/reader"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert_eq!(reader["reading_list_id"], json!(list), "{reader}");
    assert_eq!(reader["progress"]["total_issues"], json!(2), "{reader}");
    assert!(
        reader["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|source| source["display_name"] == json!("Absolute Universe")),
        "the FK-linked source must carry the list name: {reader}"
    );
}
