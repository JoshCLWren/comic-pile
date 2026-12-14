//! #6657 persisted release-gate integration: reader-entered on-sale dates
//! from real PostgreSQL rows gate every runtime candidate projection with one
//! deterministic as-of clock, no mutation or sync on the hot path.

use std::collections::HashSet;
use std::sync::Arc;

use chrono::NaiveDate;
use serde_json::Value;

use crate::db;
use crate::option_inputs::{self, OptionInputs, SnapshotRows};
use crate::reading_constraints::ValidatedReadingInputs;
use crate::reading_eligibility;
use crate::test_support;
use crate::threads::ReadingProjection;
use crate::AppState;

const READER: i32 = 9601;
const ABSOLUTE: i32 = 9611;
const SEQUENCE: i32 = 9612;
const UNRELATED: i32 = 9613;
const ABSOLUTE_ISSUE: i32 = 9621;
const SEQUENCE_TWO: i32 = 9632;
const SEQUENCE_THREE: i32 = 9633;

fn day(raw: &str) -> NaiveDate {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").expect("fixture date")
}

fn snapshot_statement() -> String {
    format!(
        "WITH me AS (SELECT $1::int AS user_id),\n{},\n{}\nSELECT value::text FROM snapshot",
        super::snapshot_ctes(),
        super::snapshot_projection()
    )
}

async fn fixture() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("fixture connection");
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES (9601, 'release-gate', NOW());

        INSERT INTO threads
            (id, user_id, title, issues_remaining, queue_position, status, created_at, catalog_series_id)
        VALUES
            (9611, 9601, 'Absolute Batman: Beyond Ark M', 1, 1, 'active', NOW(), NULL),
            (9612, 9601, 'Sequence Series', 2, 2, 'active', NOW(), NULL),
            (9613, 9601, 'Unrelated Series', 1, 3, 'active', NOW(), NULL);

        INSERT INTO issues
            (id, thread_id, issue_number, status, created_at, position, catalog_issue_id, on_sale_date)
        VALUES
            (9621, 9611, '1', 'unread', NOW(), 1, NULL, '2026-12-16'),
            (9631, 9612, '1', 'read', NOW(), 1, NULL, '2026-11-01'),
            (9632, 9612, '2', 'unread', NOW(), 2, NULL, '2026-12-20'),
            (9633, 9612, '3', 'unread', NOW(), 3, NULL, '2026-12-14'),
            (9641, 9613, '1', 'unread', NOW(), 1, NULL, NULL);
        "#,
    )
    .await
    .expect("seed release-gate fixture");
    drop(conn);
    (state, guard)
}

async fn load_option_inputs(state: &AppState, user_id: i32) -> OptionInputs {
    let conn = db::checkout(state).await.expect("snapshot connection");
    let encoded: String = conn
        .query_one(&snapshot_statement(), &[&user_id])
        .await
        .expect("snapshot row")
        .get(0);
    drop(conn);
    let rows: SnapshotRows = serde_json::from_str(&encoded).expect("decode snapshot");
    option_inputs::assemble_snapshot(rows).expect("assemble snapshot")
}

fn with_as_of(base: &OptionInputs, as_of: &str) -> ValidatedReadingInputs {
    let mut inputs = base.clone();
    inputs.as_of_date = Some(day(as_of));
    option_inputs::validated_contained(inputs).expect("validated inputs")
}

fn eligible_threads(validated: &ValidatedReadingInputs) -> HashSet<i32> {
    validated
        .eligible_frontiers()
        .expect("eligible frontiers")
        .iter()
        .map(|frontier| frontier.thread_id)
        .collect()
}

/// Every runtime candidate projection must read the same eligible set: the
/// queue/thread projection (`evaluate`), the Roll/frontier projection
/// (`eligible_frontiers`) and the ReadingProjection used by list responses.
fn assert_projection_agreement(validated: &ValidatedReadingInputs) {
    let evaluated: HashSet<i32> = reading_eligibility::evaluate(validated)
        .expect("evaluate")
        .values()
        .filter(|state| state.eligible)
        .map(|state| state.thread_id)
        .collect();
    let frontiers = eligible_threads(validated);
    let projected = ReadingProjection::build(validated)
        .expect("reading projection")
        .candidates;
    assert_eq!(evaluated, frontiers, "evaluate vs eligible_frontiers");
    assert_eq!(
        frontiers, projected,
        "eligible_frontiers vs ReadingProjection"
    );
}

fn frontier_release_dates(validated: &ValidatedReadingInputs) -> HashSet<(i32, String)> {
    validated
        .frontier_blockers()
        .expect("frontier blockers")
        .into_iter()
        .filter_map(|frontier| frontier.release_date.map(|date| (frontier.thread_id, date)))
        .collect()
}

#[tokio::test]
async fn persisted_future_on_sale_date_gates_every_projection_until_the_local_release_day() {
    let (state, _guard) = fixture().await;
    let base = load_option_inputs(&state, READER).await;

    // Dec 11 and Dec 15: the exact #6657 fixture row is excluded from every
    // candidate projection while the unrelated thread stays offered.
    for as_of in ["2026-12-11", "2026-12-15"] {
        let validated = with_as_of(&base, as_of);
        assert_eq!(
            eligible_threads(&validated),
            HashSet::from([UNRELATED]),
            "as_of {as_of}"
        );
        assert_projection_agreement(&validated);
        assert_eq!(
            frontier_release_dates(&validated),
            HashSet::from([
                (ABSOLUTE, "2026-12-16".to_string()),
                (SEQUENCE, "2026-12-20".to_string()),
            ]),
            "as_of {as_of}"
        );

        let states = reading_eligibility::evaluate(&validated).expect("evaluate");
        let absolute = &states[&ABSOLUTE];
        assert!(!absolute.eligible, "as_of {as_of}");
        assert_eq!(absolute.next_issue_id, Some(ABSOLUTE_ISSUE));
        let release = absolute
            .blockers
            .iter()
            .find(|blocker| blocker.kind == "release_date")
            .expect("typed release blocker");
        assert_eq!(release.release_date.as_deref(), Some("2026-12-16"));
        // Released #3 never leapfrogs the future #2.
        assert_eq!(states[&SEQUENCE].next_issue_id, Some(SEQUENCE_TWO));
        assert!(
            !states[&SEQUENCE].blockers.is_empty(),
            "sequence thread keeps its release blocker"
        );
        assert!(
            !eligible_threads(&validated)
                .iter()
                .any(|thread| *thread == SEQUENCE),
            "sequence thread stays out of the offer pool"
        );
        assert!(
            !validated
                .eligible_frontiers()
                .expect("frontiers")
                .iter()
                .any(|frontier| frontier.issue_id == SEQUENCE_THREE),
            "released #3 is never offered while #2 is future"
        );
    }

    // Dec 16: the same row is eligible with no mutation or sync of any kind.
    let validated = with_as_of(&base, "2026-12-16");
    assert_eq!(
        eligible_threads(&validated),
        HashSet::from([ABSOLUTE, UNRELATED])
    );
    assert_projection_agreement(&validated);
    let states = reading_eligibility::evaluate(&validated).expect("evaluate");
    assert!(states[&ABSOLUTE].eligible);
    assert!(states[&ABSOLUTE].blockers.is_empty());
    assert!(!states[&SEQUENCE].eligible, "still gated until Dec 20");

    let conn = db::checkout(&state).await.expect("verification connection");
    let row = conn
        .query_one(
            "SELECT status, on_sale_date::text FROM issues WHERE id = $1",
            &[&ABSOLUTE_ISSUE],
        )
        .await
        .expect("issue row");
    assert_eq!(row.get::<_, String>(0), "unread");
    assert_eq!(
        row.get::<_, Option<String>>(1).as_deref(),
        Some("2026-12-16")
    );
    drop(conn);

    // Postponement to Dec 23 blocks the same row again on Dec 16.
    let conn = db::checkout(&state).await.expect("postpone connection");
    conn.execute(
        "UPDATE issues SET on_sale_date = '2026-12-23' WHERE id = $1",
        &[&ABSOLUTE_ISSUE],
    )
    .await
    .expect("postpone on-sale date");
    drop(conn);
    let postponed_base = load_option_inputs(&state, READER).await;
    let validated = with_as_of(&postponed_base, "2026-12-16");
    assert_eq!(
        eligible_threads(&validated),
        HashSet::from([UNRELATED]),
        "postponed row is excluded again"
    );
    assert_projection_agreement(&validated);
    assert_eq!(
        frontier_release_dates(&validated),
        HashSet::from([
            (ABSOLUTE, "2026-12-23".to_string()),
            (SEQUENCE, "2026-12-20".to_string()),
        ])
    );

    // Clearing the date restores legacy eligibility on any as-of day.
    let conn = db::checkout(&state).await.expect("clear connection");
    conn.execute(
        "UPDATE issues SET on_sale_date = NULL WHERE id = $1",
        &[&ABSOLUTE_ISSUE],
    )
    .await
    .expect("clear on-sale date");
    drop(conn);
    let cleared_base = load_option_inputs(&state, READER).await;
    let validated = with_as_of(&cleared_base, "2026-12-11");
    assert_eq!(
        eligible_threads(&validated),
        HashSet::from([ABSOLUTE, UNRELATED]),
        "cleared date restores legacy behavior"
    );
    assert_projection_agreement(&validated);
    let states = reading_eligibility::evaluate(&validated).expect("evaluate");
    assert!(states[&ABSOLUTE].eligible);
    assert!(states[&ABSOLUTE].blockers.is_empty());
}

#[tokio::test]
async fn snapshot_release_context_is_the_documented_chicago_day() {
    let (state, _guard) = fixture().await;
    let conn = db::checkout(&state)
        .await
        .expect("release context connection");
    let encoded: String = conn
        .query_one(&snapshot_statement(), &[&READER])
        .await
        .expect("snapshot row")
        .get(0);

    let value: Value = serde_json::from_str(&encoded).expect("decode snapshot json");
    let context = value.get("release_context").cloned().unwrap_or(Value::Null);
    assert_eq!(context["timezone"].as_str(), Some("America/Chicago"));
    let as_of = context["as_of_date"]
        .as_str()
        .expect("as_of_date in release context");
    assert_eq!(as_of.len(), 10, "YYYY-MM-DD release day");

    // The context day equals the Chicago calendar day; bracket the snapshot
    // with before/after reads so a Chicago midnight race cannot flake.
    let expected_before: String = conn
        .query_one(
            "SELECT to_char((now() AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD')",
            &[],
        )
        .await
        .expect("chicago day before")
        .get(0);
    let expected_after: String = conn
        .query_one(
            "SELECT to_char((now() AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD')",
            &[],
        )
        .await
        .expect("chicago day after")
        .get(0);
    assert!(
        as_of == expected_before || as_of == expected_after,
        "release day {as_of} not in {{{expected_before}, {expected_after}}}"
    );

    // UTC-midnight boundary: 00:30 UTC on Dec 16 is still Dec 15 in Chicago
    // (CST = UTC-6), so a Dec 16 release must stay gated; 06:30 UTC is Chicago
    // midnight plus, so the release day arrives.
    let before_utc_midnight: String = conn
        .query_one(
            "SELECT to_char(('2026-12-16T00:30:00+00'::timestamptz \
             AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD')",
            &[],
        )
        .await
        .expect("utc boundary before")
        .get(0);
    assert_eq!(before_utc_midnight, "2026-12-15");
    let after_utc_midnight: String = conn
        .query_one(
            "SELECT to_char(('2026-12-16T06:30:00+00'::timestamptz \
             AT TIME ZONE 'America/Chicago')::date, 'YYYY-MM-DD')",
            &[],
        )
        .await
        .expect("utc boundary after")
        .get(0);
    assert_eq!(after_utc_midnight, "2026-12-16");
    drop(conn);

    // End-to-end: feeding the Chicago day derived from just after UTC midnight
    // into the evaluator keeps the Dec 16 release gated (no premature unlock).
    let base = load_option_inputs(&state, READER).await;
    let validated = with_as_of(&base, &before_utc_midnight);
    let states = reading_eligibility::evaluate(&validated).expect("evaluate");
    assert!(!states[&ABSOLUTE].eligible);
    assert_eq!(
        eligible_threads(&validated),
        HashSet::from([UNRELATED]),
        "00:30 UTC Dec 16 is still Dec 15 in Chicago"
    );
}
