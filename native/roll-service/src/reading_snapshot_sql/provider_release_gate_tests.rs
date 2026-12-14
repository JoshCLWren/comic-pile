//! #6660 persisted provider-date integration: a valid exact ComicVine
//! `store_date` from a confirmed exact-issue mapping gates Roll through the
//! same canonical evaluator as a reader-entered date, the reader correction
//! wins until cleared (clearing restores the provider date), and
//! missing/malformed/partial/`cover_date`-only evidence never blocks. Both
//! eligibility loaders (assembled snapshot and core transaction) must resolve
//! the identical effective date.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::NaiveDate;
use tokio::sync::MutexGuard;

use crate::auth::AuthenticatedUser;
use crate::db;
use crate::option_inputs::{self, OptionInputs, SnapshotRows};
use crate::reading_constraints::ValidatedReadingInputs;
use crate::reading_eligibility;
use crate::reading_inputs;
use crate::test_support;
use crate::AppState;

const READER: i32 = 9701;
const T_PROVIDER: i32 = 9711;
const T_READER_OVERRIDE: i32 = 9712;
const T_PARTIAL: i32 = 9713;
const T_COVER_ONLY: i32 = 9714;
const T_CANDIDATE: i32 = 9715;
const T_PRECEDENCE: i32 = 9716;
const T_ALIAS: i32 = 9717;
const T_UNMAPPED: i32 = 9718;
const T_RAW_ONLY: i32 = 9719;
const I_PROVIDER: i32 = 9721;
const I_READER_OVERRIDE: i32 = 9722;
const I_ALIAS_CANONICAL: i32 = 9727;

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

async fn fixture() -> (Arc<AppState>, MutexGuard<'static, ()>) {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("fixture connection");
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES (9701, 'provider-release-gate', NOW());

        INSERT INTO threads
            (id, user_id, title, issues_remaining, queue_position, status, created_at, catalog_series_id)
        VALUES
            (9711, 9701, 'Provider Dated', 1, 1, 'active', NOW(), NULL),
            (9712, 9701, 'Reader Override', 1, 2, 'active', NOW(), NULL),
            (9713, 9701, 'Partial Provider Date', 1, 3, 'active', NOW(), NULL),
            (9714, 9701, 'Cover Date Only', 1, 4, 'active', NOW(), NULL),
            (9715, 9701, 'Candidate Mapping', 1, 5, 'active', NOW(), NULL),
            (9716, 9701, 'Identity Precedence', 1, 6, 'active', NOW(), NULL),
            (9717, 9701, 'Alias Safety', 1, 7, 'active', NOW(), NULL),
            (9718, 9701, 'Unmapped Undated', 1, 8, 'active', NOW(), NULL),
            (9719, 9701, 'Raw Payload Only', 1, 9, 'active', NOW(), NULL);

        INSERT INTO issues
            (id, thread_id, issue_number, status, created_at, position, catalog_issue_id, on_sale_date)
        VALUES
            (9721, 9711, '1', 'unread', NOW(), 1, NULL, NULL),
            (9722, 9712, '1', 'unread', NOW(), 1, NULL, '2026-12-23'),
            (9723, 9713, '1', 'unread', NOW(), 1, NULL, NULL),
            (9724, 9714, '1', 'unread', NOW(), 1, NULL, NULL),
            (9725, 9715, '1', 'unread', NOW(), 1, NULL, NULL),
            (9726, 9716, '1', 'unread', NOW(), 1, NULL, NULL),
            (9727, 9717, '1', 'unread', NOW(), 1, NULL, NULL),
            (9729, 9718, '1', 'unread', NOW(), 1, NULL, NULL),
            (9730, 9719, '1', 'unread', NOW(), 1, NULL, NULL);
        -- The merged alias carries the only future-dated confirmed mapping in
        -- its thread; it must never gate its canonical issue.
        INSERT INTO issues
            (id, thread_id, issue_number, status, created_at, position, catalog_issue_id, merged_into_issue_id)
        VALUES
            (9728, 9717, '1-DUP', 'unread', NOW(), 2, NULL, 9727);

        INSERT INTO external_identities
            (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
            (9801, 'comicvine', 'issue', '8101', '{"store_date":"2026-12-16","cover_date":"2026-11-01"}'::json, NOW(), NOW()),
            (9802, 'comicvine', 'issue', '8102', '{"store_date":"2026-12-16"}'::json, NOW(), NOW()),
            (9803, 'comicvine', 'issue', '8103', '{"store_date":"2026-12","cover_date":"2026-12-16"}'::json, NOW(), NOW()),
            (9804, 'comicvine', 'issue', '8104', '{"cover_date":"2026-12-16"}'::json, NOW(), NOW()),
            (9805, 'comicvine', 'issue', '8105', '{"store_date":"2026-12-16"}'::json, NOW(), NOW()),
            (9806, 'comicvine', 'issue', '8106', '{"store_date":"2026-11-01"}'::json, NOW(), NOW()),
            (9807, 'comicvine', 'issue', '8107', '{"store_date":"2026-12-16"}'::json, NOW(), NOW()),
            (9808, 'comicvine', 'issue', '8108', '{"store_date":"2026-12-16"}'::json, NOW(), NOW()),
            (9809, 'comicvine', 'issue', '8109', '{"raw_provider_payload":{"store_date":"2026-12-16"}}'::json, NOW(), NOW());

        INSERT INTO issue_external_identity_mappings
            (id, issue_id, external_identity_id, status, evidence_source, confidence,
             evidence_json, created_at, updated_at)
        VALUES
            (9901, 9721, 9801, 'confirmed', 'provider-gate-test', 1.0, '{}'::json, NOW(), NOW()),
            (9902, 9722, 9802, 'confirmed', 'provider-gate-test', 1.0, '{}'::json, NOW(), NOW()),
            (9903, 9723, 9803, 'confirmed', 'provider-gate-test', 1.0, '{}'::json, NOW(), NOW()),
            (9904, 9724, 9804, 'confirmed', 'provider-gate-test', 1.0, '{}'::json, NOW(), NOW()),
            (9905, 9725, 9805, 'candidate', 'provider-gate-test', 1.0, '{}'::json, NOW(), NOW()),
            (9906, 9726, 9806, 'confirmed', 'provider-gate-test', 0.5, '{}'::json, NOW(), NOW()),
            (9907, 9726, 9807, 'confirmed', 'provider-gate-test', 1.0, '{}'::json, NOW(), NOW()),
            (9908, 9728, 9808, 'confirmed', 'provider-gate-test', 1.0, '{}'::json, NOW(), NOW()),
            (9909, 9730, 9809, 'confirmed', 'provider-gate-test', 1.0, '{}'::json, NOW(), NOW());
        "#,
    )
    .await
    .expect("seed provider release-gate fixture");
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

fn frontier_release_dates(validated: &ValidatedReadingInputs) -> HashSet<(i32, String)> {
    validated
        .frontier_blockers()
        .expect("frontier blockers")
        .into_iter()
        .filter_map(|frontier| frontier.release_date.map(|date| (frontier.thread_id, date)))
        .collect()
}

fn blocked_on(date: &str) -> HashSet<(i32, String)> {
    [
        (T_PROVIDER, date),
        (T_PRECEDENCE, "2026-12-16"),
        (T_RAW_ONLY, "2026-12-16"),
    ]
    .into_iter()
    .map(|(thread, day)| (thread, day.to_string()))
    .collect()
}

#[tokio::test]
async fn confirmed_provider_store_date_gates_like_a_reader_date() {
    let (state, _guard) = fixture().await;
    let base = load_option_inputs(&state, READER).await;

    // Dec 11: exact confirmed provider dates block; partial, cover-only,
    // candidate-only, alias-only and unmapped evidence never does. The
    // reader-entered Dec 23 on T_READER_OVERRIDE beats its provider Dec 16.
    let validated = with_as_of(&base, "2026-12-11");
    assert_eq!(
        eligible_threads(&validated),
        HashSet::from([T_PARTIAL, T_COVER_ONLY, T_CANDIDATE, T_ALIAS, T_UNMAPPED])
    );
    let mut expected_blocked = blocked_on("2026-12-16");
    expected_blocked.insert((T_READER_OVERRIDE, "2026-12-23".to_string()));
    assert_eq!(frontier_release_dates(&validated), expected_blocked);
    let evaluated: HashSet<i32> = reading_eligibility::evaluate(&validated)
        .expect("evaluate")
        .values()
        .filter(|state| state.eligible)
        .map(|state| state.thread_id)
        .collect();
    assert_eq!(evaluated, eligible_threads(&validated));

    // Dec 16: provider-dated threads unlock with no mutation or sync; the
    // reader-corrected thread stays gated to its own later date.
    let validated = with_as_of(&base, "2026-12-16");
    assert_eq!(
        eligible_threads(&validated),
        HashSet::from([
            T_PROVIDER,
            T_PARTIAL,
            T_COVER_ONLY,
            T_CANDIDATE,
            T_PRECEDENCE,
            T_ALIAS,
            T_UNMAPPED,
            T_RAW_ONLY,
        ])
    );
    assert_eq!(
        frontier_release_dates(&validated),
        HashSet::from([(T_READER_OVERRIDE, "2026-12-23".to_string())])
    );

    // Clearing the reader correction restores the provider date: gated again
    // on Dec 11 (with the provider day, not the cleared one), free Dec 16.
    let conn = db::checkout(&state).await.expect("clear connection");
    conn.execute(
        "UPDATE issues SET on_sale_date = NULL WHERE id = $1",
        &[&I_READER_OVERRIDE],
    )
    .await
    .expect("clear reader date");
    // A provider postponement lands the same way a hydration/sync refresh
    // rewrites it: the stored identity metadata moves, no issue row changes.
    conn.execute(
        "UPDATE external_identities SET metadata_json = \
         (metadata_json::jsonb || '{\"store_date\":\"2026-12-23\"}'::jsonb)::json \
         WHERE id = 9801",
        &[],
    )
    .await
    .expect("postpone provider date");
    drop(conn);

    let base = load_option_inputs(&state, READER).await;
    let validated = with_as_of(&base, "2026-12-11");
    assert_eq!(
        frontier_release_dates(&validated),
        HashSet::from([
            (T_PROVIDER, "2026-12-23".to_string()),
            (T_READER_OVERRIDE, "2026-12-16".to_string()),
            (T_PRECEDENCE, "2026-12-16".to_string()),
            (T_RAW_ONLY, "2026-12-16".to_string()),
        ]),
        "clearing restores the provider date; postponement re-gates"
    );
    let validated = with_as_of(&base, "2026-12-16");
    assert!(
        !eligible_threads(&validated).contains(&T_PROVIDER),
        "postponed provider date blocks on the old release day"
    );
    assert!(
        eligible_threads(&validated).contains(&T_READER_OVERRIDE),
        "restored provider date releases on its own day"
    );

    // The stored row still carries no reader date for the provider thread:
    // eligibility derived it, nothing backfilled the issue row.
    let conn = db::checkout(&state).await.expect("verification connection");
    let stored: Option<String> = conn
        .query_one(
            "SELECT on_sale_date::text FROM issues WHERE id = $1",
            &[&I_PROVIDER],
        )
        .await
        .expect("provider issue row")
        .get(0);
    assert_eq!(stored, None);
    let canonical: Option<String> = conn
        .query_one(
            "SELECT on_sale_date::text FROM issues WHERE id = $1",
            &[&I_ALIAS_CANONICAL],
        )
        .await
        .expect("canonical issue row")
        .get(0);
    assert_eq!(canonical, None);
    drop(conn);
}

#[tokio::test]
async fn snapshot_and_core_transaction_loaders_resolve_the_same_effective_dates() {
    let (state, _guard) = fixture().await;
    let base = load_option_inputs(&state, READER).await;
    let snapshot_dates: HashMap<i32, Option<String>> = base
        .core
        .issues
        .iter()
        .map(|issue| (issue.id, issue.on_sale_date.clone()))
        .collect();

    let mut conn = db::checkout(&state).await.expect("core connection");
    let tx = conn
        .build_transaction()
        .start()
        .await
        .expect("core transaction");
    let core = reading_inputs::load_core_transaction(&tx, AuthenticatedUser::for_test(READER))
        .await
        .expect("core inputs");
    tx.rollback().await.expect("core rollback");
    drop(conn);

    let core_dates: HashMap<i32, Option<String>> = core
        .issues
        .iter()
        .map(|issue| (issue.id, issue.on_sale_date.clone()))
        .collect();
    assert_eq!(core_dates, snapshot_dates, "loaders must agree per issue");
    // Spot-check the resolution itself, not just the agreement.
    assert_eq!(core_dates[&I_PROVIDER].as_deref(), Some("2026-12-16"));
    assert_eq!(
        core_dates[&I_READER_OVERRIDE].as_deref(),
        Some("2026-12-23")
    );
    assert_eq!(core_dates[&I_ALIAS_CANONICAL], None);
    assert!(
        !core_dates.contains_key(&9728),
        "the merged alias is never an eligibility input"
    );
}
