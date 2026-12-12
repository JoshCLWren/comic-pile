#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #4026 / #6436 DB-backed HTTP regressions for explicit-target CBL replacement.
//!
//! Every test runs the mounted axum router against a disposable PostgreSQL
//! database loaded from the canonical migrations. It proves that the
//! replacement service targets an exact owned list ID, rejects stale/canceled
//! writes atomically, keeps manual extras unless approved, restores only
//! list membership on Undo without reversing later read events, and exposes
//! the latest reversible snapshot only while it still applies.

#[path = "reading_list_replacement/support.rs"]
mod support;

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::router;
use serde_json::{json, Value};
use support::*;
use tower::ServiceExt;

// Markers for scripts/check_native_route_db_tests.mjs (it scans this test crate
// for DB-harness usage and route literals; the actual harness lives in support).
#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "test_support::database_url test_support::reset_for_test";

#[tokio::test]
async fn preview_is_read_only_and_targets_explicit_owned_list() {
    let fixture = setup().await;
    let before_target = list_ids(&fixture.state, TARGET_LIST_ID).await;
    let before_other = list_ids(&fixture.state, OTHER_LIST_ID).await;

    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:preview"),
        preview_body(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(body["target_list_id"], TARGET_LIST_ID, "{body}");
    assert_eq!(body["source_list_id"], SOURCE_LIST_ID, "{body}");
    assert_eq!(body["content_hash"], HASH, "{body}");
    assert_eq!(body["revision_sha"], REVISION, "{body}");
    assert_eq!(body["before"].as_array().unwrap().len(), 2, "{body}");
    assert_eq!(body["after"].as_array().unwrap().len(), 3, "{body}");
    assert_eq!(
        body["omitted_manual_issue_ids"],
        json!([ISSUE_MANUAL]),
        "{body}"
    );

    // A canceled preview writes nothing at all.
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        before_target
    );
    assert_eq!(list_ids(&fixture.state, OTHER_LIST_ID).await, before_other);
}

#[tokio::test]
async fn commit_targets_one_list_without_touching_same_named_other_list() {
    let fixture = setup().await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let body = json!({
        "source_list_id": SOURCE_LIST_ID,
        "content_hash": HASH,
        "revision_sha": REVISION,
        "expected_updated_at": token,
        "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
        "idempotency_key": "same-name-alpha-flight",
    });

    let (status, result) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        body,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {result}");
    assert_eq!(result["target_list_id"], TARGET_LIST_ID, "{result}");
    assert!(result["snapshot_id"].as_i64().unwrap() > 0, "{result}");

    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_A, ISSUE_B, ISSUE_MANUAL],
        "the explicitly selected list must be replaced in source order"
    );
    assert_eq!(
        list_ids(&fixture.state, OTHER_LIST_ID).await,
        vec![ISSUE_A],
        "an identically named list must never be targeted by name"
    );
}

#[tokio::test]
async fn stale_version_and_stale_source_are_atomic_no_ops() {
    let fixture = setup().await;
    let before = list_ids(&fixture.state, TARGET_LIST_ID).await;

    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": "2000-01-01T00:00:00Z",
            "issue_ids": [ISSUE_A],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{status} {body}");
    assert_eq!(
        body["detail"]["code"], "reading_list_replacement_stale",
        "{body}"
    );

    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": "stale-hash",
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{status} {body}");
    assert_eq!(
        body["detail"]["code"], "cbl_source_revision_stale",
        "{body}"
    );
    assert_eq!(list_ids(&fixture.state, TARGET_LIST_ID).await, before);
    let conn = fixture.state.pool.get().await.unwrap();
    let snapshots: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_replacement_snapshots WHERE list_id = $1",
            &[&TARGET_LIST_ID],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(snapshots, 0, "stale commits must not retain a snapshot");
}

#[tokio::test]
async fn omitted_manual_entry_requires_explicit_approval() {
    let fixture = setup().await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{status} {body}");
    assert_eq!(
        body["detail"]["code"], "manual_entry_removal_requires_confirmation",
        "{body}"
    );
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_MANUAL, ISSUE_B]
    );

    // With explicit approval the reviewed membership is applied exactly.
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B],
            "confirm_manual_removals": true,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_A, ISSUE_B]
    );
}

#[tokio::test]
async fn deselected_source_entry_is_not_a_manual_removal() {
    // #6093: an unchecked CBL entry is a source decision, not a manual removal.
    let fixture = setup().await;
    let decisions = json!({ "4026121": false });
    let mut preview = preview_body();
    preview["entry_decisions"] = decisions.clone();
    let uri = format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:preview");
    let (status, body) = post(&fixture, &uri, preview).await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(
        body["omitted_manual_issue_ids"],
        json!([ISSUE_MANUAL]),
        "{body}"
    );

    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "entry_decisions": decisions,
            "issue_ids": [ISSUE_A, ISSUE_MANUAL],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    let mut ids = list_ids(&fixture.state, TARGET_LIST_ID).await;
    ids.sort_unstable();
    assert_eq!(ids, vec![ISSUE_A, ISSUE_MANUAL]);
}

#[tokio::test]
async fn requested_collection_excluded_saved_entry_survives_commit() {
    // A saved entry the adoption engine resolves but does not adopt
    // (collection-excluded, adoption_decision 'excluded' with a resolved id)
    // is shown checked in the review and sent in request.issue_ids, so the
    // commit must keep it instead of silently dropping it from the list.
    let fixture = setup().await;
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO collection_exclusions (id, user_id, issue_id, created_at)
         SELECT 4026500, user_id, $1, NOW() FROM custom_cbl_lists WHERE id = $2",
        &[&ISSUE_B, &TARGET_LIST_ID],
    )
    .await
    .unwrap();
    drop(conn);

    // The preview keeps the checked saved row in the after projection while
    // still reporting only true manual extras as omitted.
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:preview"),
        preview_body(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(
        body["omitted_manual_issue_ids"],
        json!([ISSUE_MANUAL]),
        "{body}"
    );
    let after_ids: Vec<i64> = body["after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["issue_id"].as_i64().unwrap())
        .collect();
    assert!(
        after_ids.contains(&(ISSUE_B as i64)),
        "the saved collection-excluded row must stay in the reviewed after state: {body}"
    );

    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "idempotency_key": "excluded-saved-entry-kept",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(
        body["applied_issue_ids"],
        json!([ISSUE_A, ISSUE_MANUAL, ISSUE_B]),
        "the requested saved entry must be applied, not dropped: {body}"
    );
    assert_eq!(
        body["preserved_manual_issue_ids"],
        json!([ISSUE_MANUAL]),
        "{body}"
    );
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_A, ISSUE_MANUAL, ISSUE_B],
        "a requested saved entry the source excluded must survive the commit"
    );
    assert_eq!(
        list_ids(&fixture.state, OTHER_LIST_ID).await,
        vec![ISSUE_A],
        "the same-named other list must stay untouched"
    );
}

#[tokio::test]
async fn undo_restores_only_list_membership_and_keeps_later_read_event() {
    let fixture = setup().await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "overlap_decisions": [
                {"continuing_external_identity_id": 4026111, "waiting_external_identity_id": 4026110}
            ],
            "idempotency_key": "undo-flow",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    let snapshot_id = body["snapshot_id"].as_i64().unwrap();

    let conn = fixture.state.pool.get().await.unwrap();
    let committed_overlap: i32 = conn
        .query_one(
            "SELECT continuing_external_identity_id FROM custom_cbl_overlap_decisions WHERE list_id = $1",
            &[&TARGET_LIST_ID],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        committed_overlap, 4026111,
        "approved overlap must be committed"
    );
    drop(conn);

    // A read event that happens after the replacement is independent history.
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO events (id, type, timestamp, issue_id) VALUES (4026500, 'read', NOW(), $1)",
        &[&ISSUE_A],
    )
    .await
    .unwrap();
    drop(conn);

    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:undo"),
        json!({
            "expected_updated_at": token,
            "snapshot_id": snapshot_id,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(
        body["restored_issue_ids"],
        json!([ISSUE_MANUAL, ISSUE_B]),
        "{body}"
    );
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_MANUAL, ISSUE_B]
    );
    assert_eq!(
        list_ids(&fixture.state, OTHER_LIST_ID).await,
        vec![ISSUE_A],
        "Undo must not affect another owned list"
    );

    let conn = fixture.state.pool.get().await.unwrap();
    let intent_row = conn
        .query_one(
            "SELECT is_checkpoint, gate, skipped FROM custom_cbl_entries
             WHERE list_id = $1 AND issue_id = $2",
            &[&TARGET_LIST_ID, &ISSUE_MANUAL],
        )
        .await
        .unwrap();
    let restored_intent = (
        intent_row.get::<_, bool>(0),
        intent_row.get::<_, String>(1),
        intent_row.get::<_, bool>(2),
    );
    assert_eq!(
        restored_intent,
        (true, "hold".to_string(), true),
        "Undo must restore exact gating decisions, not just membership"
    );
    let restored_overlap: i32 = conn
        .query_one(
            "SELECT continuing_external_identity_id FROM custom_cbl_overlap_decisions
             WHERE list_id = $1",
            &[&TARGET_LIST_ID],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        restored_overlap, 4026110,
        "Undo must restore the saved overlap choice"
    );

    let events: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM events WHERE issue_id = $1",
            &[&ISSUE_A],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(events, 1, "Undo must not reverse a later read event");
    let undone: bool = conn
        .query_one(
            "SELECT undone_at IS NOT NULL FROM custom_cbl_replacement_snapshots WHERE id = $1",
            &[&(snapshot_id as i32)],
        )
        .await
        .unwrap()
        .get(0);
    assert!(undone, "the snapshot must be consumed exactly once");
}

#[tokio::test]
async fn duplicate_commit_replays_one_snapshot_and_undo_is_stale_guarded() {
    let fixture = setup().await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let body = json!({
        "source_list_id": SOURCE_LIST_ID,
        "content_hash": HASH,
        "revision_sha": REVISION,
        "expected_updated_at": token,
        "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
        "idempotency_key": "duplicate-submit",
    });
    let (first_status, first) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        body.clone(),
    )
    .await;
    assert_eq!(first_status, StatusCode::OK, "{first_status} {first}");

    // The list version changed, so the identical retry's stale token normally
    // fails; the idempotency replay must win and return the original snapshot.
    let (second_status, second) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        body,
    )
    .await;
    assert_eq!(second_status, StatusCode::OK, "{second_status} {second}");
    assert_eq!(second["replayed"], true, "{second}");
    assert_eq!(
        second["snapshot_id"], first["snapshot_id"],
        "a retry must not create a second replacement"
    );

    let conn = fixture.state.pool.get().await.unwrap();
    let count: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_replacement_snapshots WHERE list_id = $1",
            &[&TARGET_LIST_ID],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1, "{count}");
    drop(conn);

    // Undo with the pre-replacement token must fail closed with no writes.
    let (status, body) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:undo"),
        json!({"expected_updated_at": token}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{status} {body}");
    assert_eq!(body["detail"]["code"], "replacement_undo_stale", "{body}");
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_A, ISSUE_B, ISSUE_MANUAL]
    );
}

#[tokio::test]
async fn duplicate_undo_replays_the_original_restoration() {
    let fixture = setup().await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, commit) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "idempotency_key": "undo-retry-commit",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {commit}");

    let undo_body = json!({
        "expected_updated_at": commit["updated_at"],
        "snapshot_id": commit["snapshot_id"],
        "idempotency_key": "undo-retry-key",
    });
    let uri = format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:undo");
    let (first_status, first) = post(&fixture, &uri, undo_body.clone()).await;
    assert_eq!(first_status, StatusCode::OK, "{first_status} {first}");
    assert_eq!(first["replayed"], false, "{first}");

    // The first Undo advanced `updated_at`, but an exact retry must replay the
    // stored Undo response rather than fail the stale-version guard.
    let (second_status, second) = post(&fixture, &uri, undo_body).await;
    assert_eq!(second_status, StatusCode::OK, "{second_status} {second}");
    for field in ["snapshot_id", "updated_at", "restored_issue_ids"] {
        assert_eq!(second[field], first[field], "{field}: {first} vs {second}");
    }
    assert_eq!(second["replayed"], true, "{second}");
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_MANUAL, ISSUE_B],
        "a replayed Undo must not write the list again"
    );

    let conn = fixture.state.pool.get().await.unwrap();
    let undone: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_replacement_snapshots
             WHERE list_id = $1 AND undone_at IS NOT NULL",
            &[&TARGET_LIST_ID],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(undone, 1, "{undone}");
}

#[tokio::test]
async fn sibling_commit_writers_racing_one_key_replay_one_snapshot() {
    let fixture = setup().await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let body = json!({
        "source_list_id": SOURCE_LIST_ID,
        "content_hash": HASH,
        "revision_sha": REVISION,
        "expected_updated_at": token,
        "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
        "idempotency_key": "concurrent-sibling-writers",
    });
    let uri = format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements");

    // The user-row lock must serialize sibling writers and let the loser replay
    // the winner's snapshot instead of racing a second replacement.
    let (first, second) = tokio::join!(
        post(&fixture, &uri, body.clone()),
        post(&fixture, &uri, body)
    );
    assert_eq!(first.0, StatusCode::OK, "{} {}", first.0, first.1);
    assert_eq!(second.0, StatusCode::OK, "{} {}", second.0, second.1);
    assert_eq!(
        first.1["snapshot_id"], second.1["snapshot_id"],
        "both sibling writers must observe one snapshot: {:?} {:?}",
        first.1, second.1
    );
    assert!(
        first.1["replayed"] == true || second.1["replayed"] == true,
        "exactly one sibling must replay the committed snapshot"
    );

    let conn = fixture.state.pool.get().await.unwrap();
    let snapshots: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_replacement_snapshots WHERE list_id = $1",
            &[&TARGET_LIST_ID],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(snapshots, 1, "{snapshots}");
    assert_eq!(
        list_ids(&fixture.state, TARGET_LIST_ID).await,
        vec![ISSUE_A, ISSUE_B, ISSUE_MANUAL]
    );
}

#[tokio::test]
async fn latest_snapshot_returns_committed_snapshot_for_owner() {
    let fixture = setup().await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, commit) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "idempotency_key": "snapshot-latest-success",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {commit}");

    let (status, body) = get(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacement-snapshots/latest"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");
    assert_eq!(body["snapshot_id"], commit["snapshot_id"], "{body}");
    assert_eq!(body["expected_updated_at"], commit["updated_at"], "{body}");
    assert_eq!(body["source_label"], "Alpha Flight", "{body}");
}

#[tokio::test]
async fn latest_snapshot_404_when_none_exists_after_undo_and_after_newer_save() {
    let fixture = setup().await;
    let uri = format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacement-snapshots/latest");

    let (status, body) = get(&fixture, &uri).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{status} {body}");

    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, commit) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "idempotency_key": "snapshot-latest-undo",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {commit}");

    let (status, undo) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements:undo"),
        json!({
            "expected_updated_at": commit["updated_at"],
            "snapshot_id": commit["snapshot_id"],
            "idempotency_key": "snapshot-latest-undo-key",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {undo}");

    let (status, body) = get(&fixture, &uri).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{status} {body}");

    // New replacement creates a fresh un-undone snapshot...
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, commit2) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "idempotency_key": "snapshot-latest-newer-save",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {commit2}");
    let (status, body) = get(&fixture, &uri).await;
    assert_eq!(status, StatusCode::OK, "{status} {body}");

    // ...but a later save makes that snapshot stale (version no longer matches).
    let conn = fixture.state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE custom_cbl_lists SET updated_at = NOW() + INTERVAL '5 minutes' WHERE id = $1",
        &[&TARGET_LIST_ID],
    )
    .await
    .unwrap();
    let (status, body) = get(&fixture, &uri).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{status} {body}");
}

#[tokio::test]
async fn latest_snapshot_404_for_other_reader() {
    let fixture = setup().await;
    let token = updated_at(&fixture.state, TARGET_LIST_ID).await;
    let (status, commit) = post(
        &fixture,
        &format!("/api/v2/reading-lists/{TARGET_LIST_ID}/replacements"),
        json!({
            "source_list_id": SOURCE_LIST_ID,
            "content_hash": HASH,
            "revision_sha": REVISION,
            "expected_updated_at": token,
            "issue_ids": [ISSUE_A, ISSUE_B, ISSUE_MANUAL],
            "idempotency_key": "snapshot-latest-cross-owner",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{status} {commit}");

    // Register a different reader and try to read the first reader's snapshot.
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let username = format!("other-{suffix}");
    let register = Request::builder()
        .method("POST")
        .uri("/api/v2/auth/register")
        .header("x-forwarded-for", "2001:db8::99")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "username": username,
                "email": format!("{username}@example.com"),
                "password": "correct-horse-battery",
            })
            .to_string(),
        ))
        .unwrap();
    let response = router(fixture.state.clone())
        .oneshot(register)
        .await
        .unwrap();
    let status_reg = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body_reg: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(status_reg, StatusCode::OK, "{body_reg}");
    let other_token = body_reg["access_token"].as_str().unwrap().to_owned();

    let request = Request::builder()
        .method("GET")
        .uri(format!(
            "/api/v2/reading-lists/{TARGET_LIST_ID}/replacement-snapshots/latest"
        ))
        .header(header::AUTHORIZATION, format!("Bearer {other_token}"))
        .body(Body::empty())
        .unwrap();
    let response = router(fixture.state.clone())
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::NOT_FOUND, "{status} {body}");
}
