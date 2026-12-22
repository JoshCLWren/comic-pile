#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7647 DB-backed HTTP regression for the typed replacement snapshot storage:
//! a commit dual-writes the typed tables, and replay, latest-snapshot and undo
//! keep working from those tables alone after the legacy JSON is corrupted.

#[path = "reading_list_replacement/support.rs"]
mod support;

use axum::http::StatusCode;
use serde_json::json;
use support::*;

// Markers for scripts/check_native_route_db_tests.mjs (it scans this test crate
// for DB-harness usage and route literals; the actual harness lives in support).
#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "test_support::database_url test_support::reset_for_test";

async fn typed_count(fixture: &Fixture, table: &str, snapshot_id: i32) -> i64 {
    let conn = fixture.state.pool.get().await.unwrap();
    conn.query_one(
        &format!("SELECT COUNT(*)::bigint FROM {table} WHERE snapshot_id = $1"),
        &[&snapshot_id],
    )
    .await
    .unwrap()
    .get(0)
}

async fn result_ids(fixture: &Fixture, snapshot_id: i32, kind: &str) -> Vec<i32> {
    let conn = fixture.state.pool.get().await.unwrap();
    conn.query(
        "SELECT issue_id FROM cbl_replacement_result_issues
         WHERE snapshot_id = $1 AND kind = $2 ORDER BY position",
        &[&snapshot_id, &kind],
    )
    .await
    .unwrap()
    .into_iter()
    .map(|row| row.get(0))
    .collect()
}

#[tokio::test]
async fn typed_tables_are_dual_written_and_serve_every_read_after_json_loss() {
    let fixture = setup().await;
    // Give the saved manual entry a checkpoint target so Undo must restore it.
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE custom_cbl_entries SET checkpoint_target_issue_ids = $1::text::json
         WHERE list_id = $2 AND issue_id = $3",
        &[&format!("[{ISSUE_B}]"), &TARGET_LIST_ID, &ISSUE_MANUAL],
    )
    .await
    .unwrap();
    drop(conn);

    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let body = json!({
        "source_list_id": SOURCE_LIST_ID,
        "content_hash": HASH,
        "revision_sha": REVISION,
        "expected_updated_at": token,
        "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
        "entry_intents": {(ISSUE_B.to_string()): {
            "is_checkpoint": true,
            "checkpoint_target_issue_ids": [ISSUE_A],
            "gate": "after_previous",
            "skipped": false,
        }},
        "overlap_decisions": [
            {"continuing_external_identity_id": 4026111, "waiting_external_identity_id": 4026110}
        ],
        "idempotency_key": "typed-state-dual-write",
    });
    let commit_uri = format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements");
    let (status, commit) = post(&fixture, &commit_uri, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{status} {commit}");
    let snapshot_id = commit["snapshot_id"].as_i64().unwrap() as i32;

    // before (2 entries, 1 checkpoint target, 1 overlap) + after (3 entries,
    // 2 checkpoint targets: the ISSUE_B intent plus the retained manual entry,
    // 1 overlap), and the response id rows.
    assert_eq!(
        typed_count(&fixture, "cbl_replacement_states", snapshot_id).await,
        2
    );
    assert_eq!(
        typed_count(&fixture, "cbl_replacement_state_entries", snapshot_id).await,
        5
    );
    assert_eq!(
        typed_count(
            &fixture,
            "cbl_replacement_state_checkpoint_targets",
            snapshot_id
        )
        .await,
        3
    );
    assert_eq!(
        typed_count(
            &fixture,
            "cbl_replacement_state_overlap_decisions",
            snapshot_id
        )
        .await,
        2
    );
    assert_eq!(result_ids(&fixture, snapshot_id, "applied").await.len(), 3);
    assert_eq!(
        result_ids(&fixture, snapshot_id, "preserved_manual").await,
        vec![ISSUE_MANUAL]
    );
    assert_eq!(
        typed_count(&fixture, "cbl_replacement_undo_responses", snapshot_id).await,
        0,
        "an unapplied Undo has no stored undo response"
    );

    // Dual write is still on: the JSON columns hold the same state.
    let conn = fixture.state.pool.get().await.unwrap();
    let json_entries: i64 = conn
        .query_one(
            "SELECT jsonb_array_length(before_state_json -> 'entries')::bigint
             FROM custom_cbl_replacement_snapshots WHERE id = $1",
            &[&snapshot_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(json_entries, 2, "the legacy JSON column is still written");

    // Cutover proof: destroy the legacy JSON. Every read below must now come
    // from the typed tables.
    conn.execute(
        "UPDATE custom_cbl_replacement_snapshots
         SET before_state_json = '{}'::jsonb, after_state_json = '{}'::jsonb,
             response_json = NULL, undo_response_json = NULL
         WHERE id = $1",
        &[&snapshot_id],
    )
    .await
    .unwrap();
    drop(conn);

    let latest_uri = format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacement-snapshots/latest");
    let (status, latest) = get(&fixture, &latest_uri).await;
    assert_eq!(status, StatusCode::OK, "{status} {latest}");
    assert_eq!(latest["snapshot_id"], commit["snapshot_id"]);
    assert_eq!(latest["expected_updated_at"], commit["updated_at"]);

    let (status, replay) = post(&fixture, &commit_uri, body).await;
    assert_eq!(status, StatusCode::OK, "{status} {replay}");
    assert_eq!(replay["replayed"], true, "{replay}");
    for field in [
        "snapshot_id",
        "updated_at",
        "applied_issue_ids",
        "preserved_manual_issue_ids",
    ] {
        assert_eq!(
            replay[field], commit[field],
            "{field}: {commit} vs {replay}"
        );
    }

    let undo_uri = format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:undo");
    let undo_token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let undo_body = json!({
        "expected_updated_at": undo_token,
        "snapshot_id": snapshot_id,
        "idempotency_key": "typed-state-undo",
    });
    let (status, undo) = post(&fixture, &undo_uri, undo_body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{status} {undo}");
    assert_eq!(
        undo["restored_issue_ids"],
        json!([ISSUE_MANUAL, ISSUE_B]),
        "{undo}"
    );
    let conn = fixture.state.pool.get().await.unwrap();
    let restored_targets: String = conn
        .query_one(
            "SELECT checkpoint_target_issue_ids::text FROM custom_cbl_entries
             WHERE list_id = $1 AND issue_id = $2",
            &[&TARGET_LIST_ID, &ISSUE_MANUAL],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        restored_targets,
        format!("[{ISSUE_B}]"),
        "Undo must restore the checkpoint target from the typed before state"
    );
    conn.execute(
        "UPDATE custom_cbl_replacement_snapshots
         SET undo_response_json = '{\"corrupted\": true}'::jsonb WHERE id = $1",
        &[&snapshot_id],
    )
    .await
    .unwrap();
    conn.execute(
        "UPDATE custom_cbl_lists SET updated_at = updated_at + interval '1 second'
         WHERE id = $1",
        &[&TARGET_LIST_ID],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, undo_replay) = post(&fixture, &undo_uri, undo_body).await;
    assert_eq!(status, StatusCode::OK, "{status} {undo_replay}");
    assert_eq!(undo_replay["replayed"], true, "{undo_replay}");
    for field in ["snapshot_id", "updated_at", "restored_issue_ids"] {
        assert_eq!(
            undo_replay[field], undo[field],
            "{field}: {undo} vs {undo_replay}"
        );
    }
    assert_ne!(
        updated_at(&fixture.state, TARGET_LIST_ID).await,
        undo["updated_at"].as_str().unwrap(),
        "the list version advances after Undo, but replay keeps the original Undo response version"
    );
    assert_eq!(
        result_ids(&fixture, snapshot_id, "restored").await,
        vec![ISSUE_MANUAL, ISSUE_B]
    );
}
