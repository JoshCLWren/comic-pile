use axum::extract::{Path, State};
use axum::http::StatusCode;

use crate::{
    auth::AuthenticatedUser, db, test_support, undo_apply::sessionless::undo_snapshot,
};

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
