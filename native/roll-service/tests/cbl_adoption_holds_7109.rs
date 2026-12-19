#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7109 hold-gate regression: a reader-authored `hold` on an adopted entry
//! survives a source update, new source entries stay ungated, membership is
//! duplicate-free, and Queue/Roll project the hold consistently.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

#[path = "cbl_adoption_holds_7109/stale_update_7240.rs"]
mod stale_update_7240;

const SOURCE_LIST_ID: i32 = 710_906;

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn authed_json(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    token: &str,
    csrf: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"));
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .unwrap();
    send(state, request).await
}

async fn post_commit(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    payload: Value,
) -> (StatusCode, Value) {
    authed_json(
        state,
        "POST",
        &format!("/api/v2/reading-lists/{SOURCE_LIST_ID}/adoption-commits"),
        token,
        csrf,
        Some(payload),
    )
    .await
}

async fn seed_source(state: &Arc<AppState>) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES ({SOURCE_LIST_ID}, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109-hold', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES ({SOURCE_LIST_ID}, {SOURCE_LIST_ID}, 'DC/Hold/Hold.cbl',
           'Hold Gate Source', 3, 'h-7109-hold', 'rev-7109-hold', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (7109601, 'comicvine', 'issue', '7109h-1', '{{}}'::json, NOW(), NOW()),
          (7109602, 'comicvine', 'issue', '7109h-2', '{{}}'::json, NOW(), NOW()),
          (7109603, 'comicvine', 'issue', '7109h-3', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        VALUES
          (7109701, {SOURCE_LIST_ID}, 0, 'Hold Series A', '1', 2020, 2020, 7109601, NOW()),
          (7109702, {SOURCE_LIST_ID}, 1, 'Hold Series B', '1', 2020, 2020, 7109602, NOW()),
          (7109703, {SOURCE_LIST_ID}, 2, 'Hold Series C', '1', 2020, 2020, 7109603, NOW());
        "#
    ))
    .await
    .expect("seed hold source");
}

async fn eligible_issue_ids(state: &Arc<AppState>, token: &str, csrf: &str) -> Vec<i32> {
    let (status, body) = authed_json(
        state,
        "GET",
        "/api/v2/roll/eligible-issue-ids",
        token,
        csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    body["issue_ids"]
        .as_array()
        .expect("eligible issue_ids array")
        .iter()
        .map(|value| value.as_i64().expect("issue id") as i32)
        .collect()
}

async fn mark_read(state: &Arc<AppState>, token: &str, csrf: &str, issue_id: i32) -> Value {
    let (status, body) = authed_json(
        state,
        "PATCH",
        &format!("/api/v2/issues/{issue_id}"),
        token,
        csrf,
        Some(json!({
            "status": "read",
            "source": "direct",
            "idempotency_key": format!("7109-hold-read-{issue_id}")
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    body
}

/// #7109: initial adoption creates the list; the reader then marks the middle
/// entry as a `hold` and the source advances with a fourth entry. The update
/// must keep the hold on the retained entry, leave the new entry ungated,
/// avoid duplicate membership, and let Queue and Roll agree on the hold.
#[tokio::test]
async fn adoption_update_preserves_hold_gate_and_projects_queue_and_roll_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) = test_support::seeded_user::seed_user(&state, "cp-7109-hold").await;
    seed_source(&state).await;

    let initial_payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109-hold",
        "revision_sha": "rev-7109-hold",
        "idempotency_key": "7109-hold-initial"
    });
    let (status, initial) = post_commit(&state, &token, &csrf, initial_payload).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {initial}");
    assert_eq!(initial["created_positions"], json!([0, 1, 2]), "{initial}");
    assert_eq!(initial["reused_positions"], json!([]), "{initial}");
    assert_eq!(initial["unresolved_positions"], json!([]), "{initial}");
    let list_id = initial["custom_cbl_list_id"].as_i64().expect("list id") as i32;

    let conn = db::checkout(&state).await.expect("verify connection");
    let entries: Vec<(i32, i32)> = conn
        .query(
            "SELECT issue_id, position FROM custom_cbl_entries
             WHERE list_id = $1 ORDER BY position, id",
            &[&list_id],
        )
        .await
        .expect("initial entries")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(entries.len(), 3, "{entries:?}");
    let issue_a = entries[0].0;
    let issue_b = entries[1].0;
    let issue_c = entries[2].0;

    // The reader makes the list loose and puts an explicit hold on the middle
    // entry. A loose list is the case where a hold is the only blocker.
    conn.execute(
        "UPDATE custom_cbl_lists SET mode = 'loose' WHERE id = $1",
        &[&list_id],
    )
    .await
    .expect("set loose mode");
    conn.execute(
        "UPDATE custom_cbl_entries SET gate = 'hold' WHERE list_id = $1 AND issue_id = $2",
        &[&list_id, &issue_b],
    )
    .await
    .expect("set hold gate");

    // The source advances with a fourth entry in a new series.
    conn.batch_execute(&format!(
        r#"
        UPDATE cbl_source_lists
           SET content_hash = 'h-7109-hold-2', revision_sha = 'rev-7109-hold-2'
         WHERE id = {SOURCE_LIST_ID};
        UPDATE cbl_sources SET revision_sha = 'rev-7109-hold-2' WHERE id = {SOURCE_LIST_ID};
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (7109604, 'comicvine', 'issue', '7109h-4', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        VALUES (7109704, {SOURCE_LIST_ID}, 3, 'Hold Series D', '1', 2020, 2020, 7109604, NOW());
        "#
    ))
    .await
    .expect("advance hold source");
    drop(conn);

    let update_payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109-hold-2",
        "revision_sha": "rev-7109-hold-2",
        "idempotency_key": "7109-hold-update",
        "list_version": 1
    });
    let (status, updated) = post_commit(&state, &token, &csrf, update_payload.clone()).await;
    assert_eq!(status, StatusCode::OK, "{status} {updated}");
    assert_eq!(updated["custom_cbl_list_id"], list_id, "{updated}");
    assert_eq!(updated["list_version"], 2, "{updated}");
    assert_eq!(updated["created_positions"], json!([3]), "{updated}");
    assert_eq!(updated["reused_positions"], json!([0, 1, 2]), "{updated}");
    assert_eq!(updated["unresolved_positions"], json!([]), "{updated}");

    let conn = db::checkout(&state).await.expect("verify update");
    let entries: Vec<(i32, i32, String)> = conn
        .query(
            "SELECT issue_id, position, gate FROM custom_cbl_entries
             WHERE list_id = $1 ORDER BY position, id",
            &[&list_id],
        )
        .await
        .expect("updated entries")
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        entries,
        vec![
            (issue_a, 0, "none".to_string()),
            (issue_b, 1, "hold".to_string()),
            (issue_c, 2, "none".to_string()),
            (entries[3].0, 3, "none".to_string()),
        ],
        "the hold must survive the source update and the new entry stays ungated"
    );
    let issue_d = entries[3].0;
    let distinct: i64 = conn
        .query_one(
            "SELECT count(DISTINCT issue_id)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("distinct members")
        .get(0);
    assert_eq!(distinct, 4, "no duplicate membership after the update");

    let threads: Vec<(i32, i32)> = conn
        .query(
            "SELECT i.id, t.id FROM custom_cbl_entries e
             JOIN issues i ON i.id = e.issue_id
             JOIN threads t ON t.id = i.thread_id
             WHERE e.list_id = $1 ORDER BY e.position",
            &[&list_id],
        )
        .await
        .expect("entry threads")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(threads.len(), 4);
    let thread_ids: Vec<i32> = threads.iter().map(|(_, thread)| *thread).collect();
    let queued: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM threads
             WHERE user_id = $1 AND id = ANY($2::int[]) AND queue_position >= 1",
            &[&user_id, &thread_ids],
        )
        .await
        .expect("queued threads")
        .get(0);
    assert_eq!(queued, 4, "every adopted thread must be queued once");
    drop(conn);

    // Queue projection: each adopted thread is a real queue entry.
    for thread_id in &thread_ids {
        let (status, entry) = authed_json(
            &state,
            "GET",
            &format!("/api/v2/queue-entries/{thread_id}"),
            &token,
            &csrf,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{thread_id}: {status} {entry}");
        assert!(
            entry["position"].as_i64().unwrap_or_default() >= 1,
            "{thread_id}: {entry}"
        );
    }

    // Reading List reader projects the preserved hold and its blocker.
    let (status, reader) = authed_json(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{list_id}/reader"),
        &token,
        &csrf,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {reader}");
    let reader_entries = reader["entries"].as_array().expect("reader entries");
    assert_eq!(reader_entries.len(), 4, "{reader}");
    assert_eq!(reader_entries[0]["availability"], "available", "{reader}");
    assert_eq!(reader_entries[1]["gate"], "hold", "{reader}");
    assert_eq!(reader_entries[1]["availability"], "blocked", "{reader}");
    assert!(
        reader_entries[1]["explanation"]["blocking_reasons"]
            .as_array()
            .expect("blocking reasons")
            .iter()
            .any(|reason| reason.as_str().unwrap_or_default().contains("Hold")),
        "{reader}"
    );
    assert_eq!(reader_entries[3]["gate"], "none", "{reader}");
    assert_eq!(reader_entries[3]["availability"], "blocked", "{reader}");

    // Roll eligibility follows the hold: A is the only frontier until read;
    // then B becomes available while C and D remain below the hold.
    let eligible = eligible_issue_ids(&state, &token, &csrf).await;
    assert_eq!(eligible, vec![issue_a], "{eligible:?}");
    mark_read(&state, &token, &csrf, issue_a).await;
    let eligible = eligible_issue_ids(&state, &token, &csrf).await;
    assert_eq!(eligible, vec![issue_b], "{eligible:?}");
    mark_read(&state, &token, &csrf, issue_b).await;
    let mut eligible = eligible_issue_ids(&state, &token, &csrf).await;
    eligible.sort_unstable();
    let mut expected = vec![issue_c, issue_d];
    expected.sort_unstable();
    assert_eq!(eligible, expected, "{eligible:?}");

    // An exact retry replays the update receipt without duplicating entries.
    let (replay_status, replay) = post_commit(&state, &token, &csrf, update_payload).await;
    assert_eq!(replay_status, StatusCode::OK, "{replay_status} {replay}");
    assert_eq!(replay, updated, "receipt replay must be identical");
    let conn = db::checkout(&state).await.expect("verify replay");
    let members: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("member count after replay")
        .get(0);
    assert_eq!(members, 4, "replay must not duplicate membership");
}

#[path = "cbl_adoption_holds_7109/personal_mode.rs"]
mod personal_mode;
