#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8272 release 2 of 2: drop the recommendation context JSON columns.
//!
//! Release 1 (#8363, U1798775356) added the typed tables, copied every stored
//! JSON value into them, and made archiving dual-write/dual-read the typed copy
//! while both legacy `recommendation_context` JSON columns stayed intact as the
//! rollback copy. Release 2 (U1798881364) re-ran the copy, refuses to drop
//! while any non-null JSON value lacks a typed row or fails reconstruction,
//! drops both JSON columns, and makes the archive row-json reader typed-only.

use comicpile_roll_service::db;
use comicpile_roll_service::recommendation_explanation::project_recommendation_context;
use comicpile_roll_service::test_support;

const RELEASE_TWO_SQL: &str = include_str!(
    "../../migrate/migrations/U1798881364__drop_recommendation_context_json_columns.sql"
);

/// Slice the shipped guard DO block out of the release-2 migration so the test
/// runs the exact SQL deployed by release 2 rather than a copy of it.
fn guard_sql() -> String {
    let start = RELEASE_TWO_SQL
        .find("DO $$\nDECLARE\n    missing_live")
        .expect("guard DO block start in migration");
    let rest = &RELEASE_TWO_SQL[start..];
    let end_marker = "END\n$$;";
    let end = rest.find(end_marker).expect("guard DO block end in migration");
    rest[..end + end_marker.len()].to_string()
}

async fn seed_reader(conn: &deadpool_postgres::Object, name: &str) -> (i32, Vec<i32>) {
    let email = format!("{name}@example.com");
    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ($1, $2, 'hash') RETURNING id",
            &[&name, &email],
        )
        .await
        .unwrap()
        .get(0);
    let mut thread_ids = Vec::new();
    for (position, title) in [(1, "Thread A"), (2, "Thread B")] {
        let thread_id: i32 = conn
            .query_one(
                "INSERT INTO threads (title, format, issues_remaining, queue_position, \
                     status, user_id, created_at, total_issues, reading_progress, is_blocked) \
                 VALUES ($1, 'comic', 3, $2, 'active', $3, now(), 3, 'in_progress', false) \
                 RETURNING id",
                &[&title, &position, &user_id],
            )
            .await
            .unwrap()
            .get(0);
        thread_ids.push(thread_id);
    }
    (user_id, thread_ids)
}

/// Realistic v2 recommendation_context shape (as built by reading_effort),
/// including a double that must not be serialized as an integer (`0.0`).
fn context_json(thread_ids: &[i32]) -> serde_json::Value {
    serde_json::json!({
        "context_version": 2,
        "selected_candidate": {
            "thread_id": thread_ids[0],
            "issue_id": null,
            "issue_number": "1",
            "effort_minutes": 11.25,
            "effort_band": "light",
            "effort_source": "observed_thread",
            "effort_confidence": 0.8,
            "effort_sample_count": 5
        },
        "candidate_weights": [
            {"candidate_id": thread_ids[0], "weight": 0.72, "reasons": ["bandwidth_light_favors_low_effort"], "factors": ["bandwidth_light_favors_low_effort"]},
            {"candidate_id": thread_ids[1], "weight": 0.28, "reasons": ["effort_unknown_neutral"], "factors": ["effort_unknown_neutral"]}
        ],
        "selected_weight": 0.72,
        "bandwidth": "light",
        "bandwidth_source": "default",
        "bandwidth_confidence": 0.0,
        "random_bypass": false,
        "balanced_neutrality": false,
        "algorithm_version": "v1-contextual",
        "control_mode": "contextual"
    })
}

async fn typed_context_row(
    conn: &deadpool_postgres::Object,
    event_id: i32,
) -> tokio_postgres::Row {
    conn.query_one(
        "SELECT context_version, sc_thread_id, sc_issue_id, sc_has_issue_number, \
                sc_issue_number, sc_has_effort_minutes, sc_effort_minutes, \
                sc_has_effort_band, sc_effort_band, sc_has_effort_source, \
                sc_effort_source, sc_has_effort_confidence, sc_effort_confidence, \
                sc_has_effort_sample_count, sc_effort_sample_count, \
                has_candidate_weights, candidate_weights_is_null, \
                has_selected_weight, selected_weight, has_bandwidth, bandwidth, \
                has_bandwidth_source, bandwidth_source, has_bandwidth_confidence, \
                bandwidth_confidence, has_random_bypass, random_bypass, \
                has_balanced_neutrality, balanced_neutrality, \
                has_algorithm_version, algorithm_version, \
                has_control_mode, control_mode \
         FROM public.event_recommendation_contexts WHERE event_id = $1",
        &[&event_id],
    )
    .await
    .unwrap()
}

