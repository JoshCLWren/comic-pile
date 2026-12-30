//! Sessionless per-action undo restore tests (#3230, #7926).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use crate::{auth::AuthenticatedUser, AppState, db, test_support, undo_apply::sessionless::undo_snapshot, undo_apply::UndoApplyApi};
use serde_json;
use std::sync::Arc;
use tokio::sync::MutexGuard;
use utoipa::OpenApi;

#[test]
fn sessionless_undo_is_in_the_canonical_openapi() {
    let document = serde_json::to_value(UndoApplyApi::openapi()).expect("openapi");
    let path = "/api/v2/undo/snapshots/{snapshot_id}/restore";
    let operation = &document["paths"][path]["post"];
    assert!(operation["operationId"].is_string());
    assert!(operation["responses"]["204"].as_object().is_some());
    assert!(operation["responses"]["404"].as_object().is_some());
    assert!(operation["security"].is_array());
}

async fn sessionless_fixture() -> (
    Arc<AppState>,
    AuthenticatedUser,
    MutexGuard<'static, ()>,
) {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    let connection = db::checkout(&state).await.expect("fixture connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (9201, 'sessionless-undo');
             INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, reading_progress, queue_position, status, is_blocked)
             VALUES (9301, 9201, 'Sessionless series', 1, 1, 'in_progress', 1, 'active', false);
             INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
             VALUES (9401, 9301, '1', 'read', NOW(), NOW(), 1),
                    (9402, 9301, '2', 'unread', NULL, NOW(), 2);
             UPDATE threads SET next_unread_issue_id = 9402 WHERE id = 9301;
             INSERT INTO events (id, user_id, type, timestamp, thread_id)
             VALUES (9601, 9201, 'issues_created', NOW(), 9301);
             INSERT INTO snapshots (id, user_id, event_id, created_at, expires_at, description, snapshot_kind, schema_version)
             VALUES (9501, 9201, 9601, NOW(), NOW() + interval '90 days', 'Before Edit Series add', 'delta', 2);
             SELECT public.snapshot_state_copy(9501,
               '{\"_version\": 2, \"9301\": {\"uses_issue_tracking\": true, \"issue_changes\": [{\"id\": 9401, \"number\": \"1\", \"status\": \"unread\", \"read_at\": null, \"position\": 1, \"catalog_issue_id\": null}], \"created_issues\": [{\"id\": 9402}], \"issues_remaining\": 1, \"total_issues\": 1, \"next_unread_issue_id\": 9401, \"reading_progress\": \"in_progress\", \"last_rating\": null}}'::json,
               '{}'::json);",
        )
        .await
        .expect("seed sessionless undo fixture");
    drop(connection);
    (state, AuthenticatedUser::for_test(9201), guard)
}

/// #3230: exact issue-create correction works without session storage,
/// records its event-keyed undo event, and consumes only the evidence.
#[tokio::test]
async fn sessionless_restore_applies_the_delta_without_creating_a_session() {
    let (state, user, _guard) = sessionless_fixture().await;
    let status = undo_snapshot(Path(9501), user, State(state.clone()))
        .await
        .expect("sessionless restore");
    assert_eq!(status, StatusCode::NO_CONTENT);

    let connection = db::checkout(&state).await.expect("post-undo connection");
    let created: i64 = connection
        .query_one("SELECT count(*) FROM issues WHERE id = 9402", &[])
        .await
        .expect("created issue count")
        .get(0);
    assert_eq!(created, 0, "the created issue is removed by the correction");
    let restored: String = connection
        .query_one("SELECT status FROM issues WHERE id = 9401", &[])
        .await
        .expect("restored issue")
        .get(0);
    assert_eq!(
        restored, "unread",
        "the captured issue preimage is restored"
    );
    let undo_thread: i32 = connection
        .query_one(
            "SELECT thread_id FROM events WHERE type = 'undo' AND user_id = 9201",
            &[],
        )
        .await
        .map(|row| row.get(0))
        .expect("one owner-scoped undo event");
    assert_eq!(undo_thread, 9301, "history keeps the action's thread");
    let snapshots: i64 = connection
        .query_one("SELECT count(*) FROM snapshots WHERE id = 9501", &[])
        .await
        .expect("snapshot count")
        .get(0);
    assert_eq!(snapshots, 0, "applied evidence is consumed");
}

/// #3230: the per-reader lock makes a concurrent double restore apply the
/// evidence exactly once; the loser answers as a missing snapshot.
#[tokio::test]
async fn concurrent_sessionless_restores_apply_exactly_once() {
    let (state, user, _guard) = sessionless_fixture().await;
    let first = undo_snapshot(Path(9501), user, State(state.clone()));
    let second = undo_snapshot(Path(9501), user, State(state.clone()));
    let (first, second) = tokio::join!(first, second);
    let outcomes = [first, second];
    assert_eq!(
        outcomes.iter().filter(|outcome| outcome.is_ok()).count(),
        1,
        "exactly one restore wins: {outcomes:?}"
    );
    let loser = outcomes
        .into_iter()
        .find_map(Result::err)
        .expect("one restore loses");
    assert_eq!(loser.status(), StatusCode::NOT_FOUND);

    let connection = db::checkout(&state).await.expect("post-undo connection");
    let undo_events: i64 = connection
        .query_one(
            "SELECT count(*) FROM events WHERE type = 'undo' AND user_id = 9201",
            &[],
        )
        .await
        .expect("undo events")
        .get(0);
    assert_eq!(undo_events, 1, "the correction is applied exactly once");
}

/// #3230: another reader's snapshot answers as missing and mutates nothing.
#[tokio::test]
async fn sessionless_restore_rejects_a_foreign_owner() {
    let (state, _user, _guard) = sessionless_fixture().await;
    let error = undo_snapshot(
        Path(9501),
        AuthenticatedUser::for_test(9202),
        State(state.clone()),
    )
    .await
    .expect_err("foreign evidence is not a restore point");
    assert_eq!(error.status(), StatusCode::NOT_FOUND);

    let connection = db::checkout(&state).await.expect("post-undo connection");
    let created: i64 = connection
        .query_one("SELECT count(*) FROM issues WHERE id = 9402", &[])
        .await
        .expect("created issue count")
        .get(0);
    assert_eq!(created, 1, "rejection mutates nothing");
}

/// #3230: expired evidence (past its 90-day bound) and full-replay
/// payloads answer as missing, mutate nothing, and stay stored;
/// expiration and rejection are non-destructive.
#[tokio::test]
async fn rejected_evidence_answers_as_missing_without_mutating_state() {
    // Expired evidence: past its 90-day bound. Scoped so the fixture's
    // reset guard drops before the next fixture call re-locks.
    {
        let (state, user, _guard) = sessionless_fixture().await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .execute(
                "UPDATE snapshots SET expires_at = NOW() - interval '1 day' WHERE id = 9501",
                &[],
            )
            .await
            .expect("expire evidence");
        drop(connection);
        let error = undo_snapshot(Path(9501), user, State(state.clone()))
            .await
            .expect_err("expired evidence is not a restore point");
        assert_eq!(error.status(), StatusCode::NOT_FOUND);
    }

    // Full-replay payload: retired restore-to-start shape.
    let (state, user, _guard) = sessionless_fixture().await;
    let connection = db::checkout(&state).await.expect("fixture connection");
    connection
        .batch_execute(
            "DELETE FROM public.snapshot_sessions WHERE snapshot_id = 9501;
             DELETE FROM public.snapshot_snoozes WHERE snapshot_id = 9501;
             DELETE FROM public.snapshot_queue_changes WHERE snapshot_id = 9501;
             DELETE FROM public.snapshot_blocked_changes WHERE snapshot_id = 9501;
             DELETE FROM public.snapshot_thread_states WHERE snapshot_id = 9501;
             DELETE FROM public.snapshot_state_extras WHERE snapshot_id = 9501;
             SELECT public.snapshot_state_copy(9501,
               '{\"_version\": 2, \"9301\": {\"uses_issue_tracking\": true, \"issue_states\": [{\"id\": 9401, \"number\": \"1\", \"status\": \"unread\", \"position\": 1}]}}'::json,
               '{}'::json);",
        )
        .await
        .expect("rewrite payload as full replay");
    drop(connection);
    let error = undo_snapshot(Path(9501), user, State(state.clone()))
        .await
        .expect_err("full replay payload is not a restore point");
    assert_eq!(error.status(), StatusCode::NOT_FOUND);

    let connection = db::checkout(&state)
        .await
        .expect("post-rejection connection");
    let surviving: i64 = connection
        .query_one("SELECT count(*) FROM issues WHERE id = 9402", &[])
        .await
        .expect("created issue count")
        .get(0);
    assert_eq!(surviving, 1, "rejection deletes nothing");
    let stored: i64 = connection
        .query_one("SELECT count(*) FROM snapshots WHERE id = 9501", &[])
        .await
        .expect("evidence row")
        .get(0);
    assert_eq!(stored, 1, "rejected evidence row remains stored");
}

/// #7926: undoing a rating retires the rating and its companion Roll dice
/// event by joining on the typed `dice_command_key` / `issue_command_key`
/// columns rather than `events.context` keys.
#[tokio::test]
async fn undo_rating_retires_the_rating_and_its_dice_companion() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let connection = db::checkout(&state).await.expect("fixture connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (9201, 'undo-rating');
             INSERT INTO threads (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (9301, 9201, 'Rating series', 1, 'active', 1);
             INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
             VALUES (9401, 9301, '1', 'unread', NOW(), 1);
             INSERT INTO events (id, user_id, type, timestamp, thread_id, issue_id,
                                     issue_number, rating, issues_read, context,
                                     dice_command_key, issue_command_key)
             VALUES (9601, 9201, 'rate', NOW(), 9301, 9401, '1', 5.0, 1,
                     '{\"issue_command_key\":\"rate-key-1\"}'::json,
                     NULL, 'rate-key-1');
             INSERT INTO events (id, user_id, type, timestamp, thread_id, issue_id,
                                     issue_number, rating, issues_read, context,
                                     dice_command_key, issue_command_key)
             VALUES (9602, 9201, 'rate', NOW(), 9301, 9401, '1', NULL, NULL,
                     '{\"dice_command_key\":\"roll-rating-9301-rate-key-1\"}'::json,
                     'roll-rating-9301-rate-key-1', NULL);
             INSERT INTO snapshots (id, user_id, event_id, created_at, expires_at, description, snapshot_kind, schema_version)
             VALUES (9501, 9201, 9601, NOW(), NOW() + interval '90 days', 'Before rating', 'delta', 2);
             SELECT public.snapshot_state_copy(9501,
                 '{\"_version\": 2, \"9301\": {\"uses_issue_tracking\": true, \"issue_changes\": []}}'::json,
                 '{}'::json);",
        )
        .await
        .expect("seed undo-rating fixture");
    drop(connection);
    let user = AuthenticatedUser::for_test(9201);

    let status = undo_snapshot(Path(9501), user, State(state.clone()))
        .await
        .expect("undo rating");
    assert_eq!(status, StatusCode::NO_CONTENT);

    let connection = db::checkout(&state).await.expect("post-undo connection");
    let undone: i32 = connection
        .query_one("SELECT undone_by_snapshot_id FROM events WHERE id = 9601", &[])
        .await
        .map(|row| row.get(0))
        .expect("the rating is retired");
    assert_eq!(undone, 9501, "the rating carries the undo snapshot id");
    let companion: i32 = connection
        .query_one("SELECT undone_by_snapshot_id FROM events WHERE id = 9602", &[])
        .await
        .map(|row| row.get(0))
        .expect("the dice companion is retired");
    assert_eq!(companion, 9501, "the companion dice event carries the undo snapshot id");
}

/// #8274: extras JSON is converted to typed columns (additive first release).
/// Old-style rows (JSON value present) and typed rows rebuild the same state,
/// and undo restores the same thread/issue state.
#[tokio::test]
async fn undo_restores_state_when_snapshot_extras_use_typed_values() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let connection = db::checkout(&state).await.expect("fixture connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (9201, 'extras-typed');
             INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, reading_progress, queue_position, status, is_blocked)
             VALUES (9301, 9201, 'Extras series', 1, 1, 'in_progress', 1, 'active', false);
             INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
             VALUES (9401, 9301, '1', 'read', NOW(), NOW(), 1),
                    (9402, 9301, '2', 'unread', NULL, NOW(), 2);
             UPDATE threads SET next_unread_issue_id = 9402 WHERE id = 9301;
             INSERT INTO events (id, user_id, type, timestamp, thread_id)
             VALUES (9601, 9201, 'issues_created', NOW(), 9301);
             INSERT INTO snapshots (id, user_id, event_id, created_at, expires_at, description, snapshot_kind, schema_version)
             VALUES (9501, 9201, 9601, NOW(), NOW() + interval '90 days', 'Before extras edit', 'delta', 2);
             SELECT public.snapshot_state_copy(9501,
               '{\"_version\": 2,
                 \"9301\": {\"uses_issue_tracking\": true,
                            \"issue_changes\": [{\"id\": 9401, \"number\": \"1\", \"status\": \"unread\", \"read_at\": null, \"position\": 1, \"catalog_issue_id\": null}],
                            \"created_issues\": [{\"id\": 9402}],
                            \"issues_remaining\": 1, \"total_issues\": 1,
                            \"next_unread_issue_id\": 9401, \"reading_progress\": \"in_progress\",
                            \"last_rating\": null, \"mystery_key\": \"kept\"},
                 \"99999\": {\"uses_issue_tracking\": true, \"issue_changes\": []},
                 \"_queue_changes\": {\"99998\": 7},
                 \"_blocked_changes\": {\"99997\": true}}'::json,
               '{\"current_die\": 6, \"pending_thread_id\": 99995, \"snoozed_thread_ids\": [99996]}'::json);",
        )
        .await
        .expect("seed extras fixture");
    drop(connection);

    let connection = db::checkout(&state).await.expect("inspect connection");
    let extras: i64 = connection
        .query_one("SELECT count(*) FROM public.snapshot_state_extras WHERE snapshot_id = 9501", &[])
        .await
        .expect("extras count")
        .get(0);
    assert!(extras > 0, "fixture must exercise snapshot_state_extras");

    let typed_rows: i64 = connection
        .query_one(
            "SELECT count(*) FROM public.snapshot_state_extras
             WHERE snapshot_id = 9501 AND value_kind IS NOT NULL",
            &[],
        )
        .await
        .expect("typed count")
        .get(0);
    assert_eq!(typed_rows, extras, "every extras row has typed columns");

    // Second release (#8274) dropped the legacy JSON `value` column; verify
    // every stored row round-trips through typed rebuild without loss.
    let round_trip_mismatches: i64 = connection
        .query_one(
            "WITH rebuilt AS (
                SELECT value_kind, value_text, value_int, value_bigint, value_float8, value_bool,
                       public.snapshot_state_value_json(value_kind, value_text, value_int, value_bigint, value_float8, value_bool) AS json_value
                FROM public.snapshot_state_extras
                WHERE snapshot_id = 9501
            )
            SELECT count(*)
            FROM rebuilt AS r
            CROSS JOIN LATERAL public.snapshot_state_value_parts(r.json_value) AS p
            WHERE public.snapshot_state_value_json(p.value_kind, p.value_text, p.value_int, p.value_bigint, p.value_float8, p.value_bool)::text
                  IS DISTINCT FROM r.json_value::text",
            &[],
        )
        .await
        .expect("round-trip count")
        .get(0);
    assert_eq!(
        round_trip_mismatches, 0,
        "typed value rebuild round-trips without loss"
    );

    // Before/after conversion equivalence: the typed columns rebuild the same
    // state the legacy JSON held (no silent default or discard), also
    // asserted through the read path below.
    let before_thread_json: String = connection
        .query_one("SELECT public.snapshot_thread_states_json(9501)::text", &[])
        .await
        .expect("thread json")
        .get(0);
    let before_session_json: String = connection
        .query_one("SELECT public.snapshot_session_state_json(9501)::text", &[])
        .await
        .expect("session json")
        .get(0);
    let thread_json: serde_json::Value =
        serde_json::from_str(&before_thread_json).expect("thread json parse");
    let session_json: serde_json::Value =
        serde_json::from_str(&before_session_json).expect("session json parse");
    assert_eq!(thread_json["9301"]["mystery_key"], "kept");
    assert_eq!(thread_json["9301"]["last_rating"], serde_json::Value::Null);
    assert!(thread_json["99999"].is_object(), "dangling thread entry preserved");
    assert_eq!(thread_json["_queue_changes"]["99998"], 7);
    assert_eq!(thread_json["_blocked_changes"]["99997"], true);
    assert_eq!(session_json["current_die"], 6);
    assert_eq!(session_json["pending_thread_id"], 99995);
    assert_eq!(session_json["snoozed_thread_ids"][0], 99996);

    // Simulate old-snapshot conversion: the same backfill expression maps a
    // legacy JSON value into typed columns and round-trips without loss.
    let converted: String = connection
        .query_one(
            "SELECT public.snapshot_state_value_json(p.value_kind, p.value_text, p.value_int, p.value_bigint, p.value_float8, p.value_bool)::text
             FROM public.snapshot_state_value_parts('{\"a\":1,\"b\":null,\"c\":[true,\"x\"]}'::json) AS p",
            &[],
        )
        .await
        .expect("conversion round trip")
        .get(0);
    let converted_json: serde_json::Value =
        serde_json::from_str(&converted).expect("converted json");
    assert_eq!(
        converted_json,
        serde_json::json!({"a": 1, "b": null, "c": [true, "x"]})
    );
    drop(connection);

    let status = undo_snapshot(
        Path(9501),
        AuthenticatedUser::for_test(9201),
        State(state.clone()),
    )
    .await
    .expect("undo");
    assert_eq!(status, StatusCode::NO_CONTENT);

    let connection = db::checkout(&state).await.expect("post-undo connection");
    let created: i64 = connection
        .query_one("SELECT count(*) FROM issues WHERE id = 9402", &[])
        .await
        .expect("created issue count")
        .get(0);
    assert_eq!(created, 0, "created issue removed by undo");
    let restored: String = connection
        .query_one("SELECT status FROM issues WHERE id = 9401", &[])
        .await
        .expect("restored issue")
        .get(0);
    assert_eq!(restored, "unread", "issue preimage restored");
}
/// #8274 second release: the legacy `snapshot_state_extras.value` JSON column
/// is gone, so undo replays from typed columns; text, null and dangling
/// values restore the same state and the evidence is consumed once.
#[tokio::test]
async fn undo_restores_state_from_typed_extras_after_json_drop() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let connection = db::checkout(&state).await.expect("fixture connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (9201, 'extras-drop');
             INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, reading_progress, queue_position, status, is_blocked)
             VALUES (9301, 9201, 'Drop series', 1, 1, 'in_progress', 1, 'active', false);
             INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
             VALUES (9401, 9301, '1', 'read', NOW(), NOW(), 1),
                    (9402, 9301, '2', 'unread', NULL, NOW(), 2);
             UPDATE threads SET next_unread_issue_id = 9402 WHERE id = 9301;
             INSERT INTO events (id, user_id, type, timestamp, thread_id)
             VALUES (9601, 9201, 'issues_created', NOW(), 9301);
             INSERT INTO snapshots (id, user_id, event_id, created_at, expires_at, description, snapshot_kind, schema_version)
             VALUES (9501, 9201, 9601, NOW(), NOW() + interval '90 days', 'Before drop edit', 'delta', 2);
             SELECT public.snapshot_state_copy(9501,
               '{\"_version\": 2,
                 \"9301\": {\"uses_issue_tracking\": true,
                            \"issue_changes\": [{\"id\": 9401, \"number\": \"1\", \"status\": \"unread\", \"read_at\": null, \"position\": 1, \"catalog_issue_id\": null}],
                            \"created_issues\": [{\"id\": 9402}],
                            \"issues_remaining\": 1, \"total_issues\": 1,
                            \"next_unread_issue_id\": 9401, \"reading_progress\": \"in_progress\",
                            \"last_rating\": null, \"mystery_key\": \"kept\"},
                \"99999\": {\"uses_issue_tracking\": true, \"issue_changes\": []},
                \"_queue_changes\": {\"99998\": 7},
                \"_blocked_changes\": {\"99997\": true}}'::json,
               '{\"current_die\": 6, \"pending_thread_id\": 99995, \"snoozed_thread_ids\": [99996]}'::json);",
        )
        .await
        .expect("seed extras drop fixture");
    drop(connection);
    let connection = db::checkout(&state).await.expect("inspect connection");
    // Typed columns rebuild the same observable state the legacy JSON held,
    // including a number preserved as text and an explicit JSON null.
    let thread_json_text: String = connection.query_one("SELECT public.snapshot_thread_states_json(9501)::text", &[])
        .await.expect("thread json").get(0);
    let thread_json: serde_json::Value = serde_json::from_str(&thread_json_text)
        .expect("thread json parse");
    assert_eq!(thread_json["9301"]["mystery_key"], "kept");
    assert_eq!(thread_json["9301"]["last_rating"], serde_json::Value::Null);
    assert!(thread_json["99999"].is_object(), "dangling thread entry preserved");
    assert_eq!(thread_json["_queue_changes"]["99998"], 7);
    assert_eq!(thread_json["_blocked_changes"]["99997"], true);
    let status = undo_snapshot(Path(9501), AuthenticatedUser::for_test(9201), State(state.clone()))
        .await
        .expect("undo");
    assert_eq!(status, StatusCode::NO_CONTENT);
    let connection = db::checkout(&state).await.expect("post-undo connection");
    let created: i64 = connection.query_one("SELECT count(*) FROM issues WHERE id = 9402", &[])
        .await.expect("created issue count").get(0);
    assert_eq!(created, 0, "created issue removed by undo");
    let restored: String = connection.query_one("SELECT status FROM issues WHERE id = 9401", &[])
        .await.expect("restored issue").get(0);
    assert_eq!(restored, "unread", "issue preimage restored");
    // The evidence is consumed: a second restore answers as missing.
    undo_snapshot(Path(9501), AuthenticatedUser::for_test(9201), State(state.clone()))
        .await.expect_err("consumed evidence is not a restore point");
}
/// #8274 review: malformed typed payloads must not coerce to JSON null.
#[tokio::test]
async fn snapshot_state_value_json_rejects_malformed_typed_payloads() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let connection = db::checkout(&state).await.expect("fixture connection");

    for (kind, text, intv, bigint, float8, boolv) in [
        ("text", None::<&str>, None::<i32>, None::<i64>, None::<f64>, None::<bool>),
        ("bool", None, None, None, None, None),
        ("int", None, None, None, None, None),
        ("bigint", None, None, None, None, None),
    ] {
        let err = connection
            .query_one(
                "SELECT public.snapshot_state_value_json($1, $2, $3, $4, $5, $6)::text",
                &[&kind, &text, &intv, &bigint, &float8, &boolv],
            )
            .await
            .expect_err("malformed typed payload must raise");
        let msg = err
            .as_db_error()
            .map(|e| e.message().to_string())
            .unwrap_or_else(|| err.to_string());
        assert!(
            msg.contains("missing"),
            "error should report missing payload for kind={kind}: {msg}"
        );
    }
}
