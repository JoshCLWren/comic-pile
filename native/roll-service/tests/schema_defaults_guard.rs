#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Schema defaults guard (#7592, part of #7590).
//!
//! Runs against the canonical disposable PostgreSQL schema built from every
//! migration. The guard fails when a base table gains an unmarked `json`/`jsonb`
//! column, an unconstrained `*_id`/`*_ids` column, or a foreign key without a
//! leading-column index. Exemptions are schema comments only: `external-id` for
//! provider ids, `retired-id` for a local id whose target table was removed, and
//! `legacy: #<open issue>` for debt owned by an open issue.
//!
//! A `legacy:` comment that names a closed issue fails the guard so a fix
//! cannot land while its exemption stays behind. Issue state is read only from
//! the committed `LEGACY_ISSUE_STATES` table below: the guard never calls
//! GitHub, so the check is deterministic and needs no network (#7592, #7404).
//!
//! The fixture tests prove each failure mode with a scratch table rolled back
//! inside one transaction. Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

#[path = "support/schema_defaults.rs"]
mod schema_defaults;

use schema_defaults::{evaluate, legacy_issues, load_catalog};
use std::collections::BTreeMap;
use tokio_postgres::NoTls;

/// Issue state for every `legacy:` number on the migrated schema, recorded
/// when the exemption landed. `false` (closed) fails the guard. Update an
/// entry only with evidence from the issue itself (record it in the same
/// change as the migration that adds its marker). Read the live set with
/// `SELECT DISTINCT regexp_match(col_description(...), 'legacy: #([0-9]+)')`
/// over `public`, not a grep: markers may follow a prefix such as
/// `external-id`.
const LEGACY_ISSUE_STATES: &[(i64, bool)] = &[
    (7575, true),
    (7590, true),
    (7597, false),
    (7598, false),
    (7599, false),
    (7602, false),
    (7656, false),
    (7658, false),
    (7659, true),
    (7661, false),
    (7662, false),
    (8275, false),
];

async fn connect(url: &str) -> tokio_postgres::Client {
    let (client, connection) = tokio_postgres::connect(url, NoTls)
        .await
        .unwrap_or_else(|error| panic!("connect to test database: {error}"));
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
}

/// Apply `fixture_sql` and evaluate the catalog in a transaction that is always
/// rolled back. Existing legacy markers are treated as open unless listed in
/// `closed_issues`; the migrated schema checks the recorded states instead.
async fn fixture_violations(fixture_sql: &str, closed_issues: &[i64]) -> Vec<String> {
    fixture_violations_with(fixture_sql, |states| {
        for issue in closed_issues {
            states.insert(*issue, Some(false));
        }
    })
    .await
}

/// The migrated schema, resolved from [`LEGACY_ISSUE_STATES`]. Fails closed: a
/// `legacy:` marker with no recorded state is reported as a violation, so a
/// new exemption cannot land without its owner being checked.
async fn migrated_violations() -> Vec<String> {
    let url = comicpile_roll_service::test_support::database_url().await;
    let client = connect(&url).await;
    let catalog = load_catalog(&client).await.expect("load catalog");
    let recorded: BTreeMap<i64, Option<bool>> = LEGACY_ISSUE_STATES
        .iter()
        .map(|(issue, open)| (*issue, Some(*open)))
        .collect();
    let mut states = BTreeMap::new();
    for issue in legacy_issues(&catalog) {
        states.insert(issue, recorded.get(&issue).copied().flatten());
    }
    evaluate(&catalog, &states)
}

#[tokio::test]
async fn unrecorded_legacy_marker_fails_the_guard() {
    // A new exemption without a recorded state is unresolved, and the guard
    // reports it like a closed issue instead of silently trusting it.
    let violations = fixture_violations_with(
        "CREATE TABLE public.schema_guard_unrecorded_fixture ( \
             id integer PRIMARY KEY, \
             owner_id integer\
         ); \
         COMMENT ON COLUMN public.schema_guard_unrecorded_fixture.owner_id \
             IS 'legacy: #424242';",
        |states| {
            states.insert(424242, None);
        },
    )
    .await;
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_unrecorded_fixture.owner_id")
            && violations[0].contains("#424242"),
        "{violations:#?}"
    );
}

#[tokio::test]
async fn migrated_schema_passes_the_database_defaults_guard() {
    let violations = migrated_violations().await;
    assert!(
        violations.is_empty(),
        "schema defaults violations:\n{}",
        violations.join("\n")
    );
}

/// Like [`fixture_violations`], with a caller hook to change the resolved issue
/// states without any network call.
async fn fixture_violations_with(
    fixture_sql: &str,
    configure: impl FnOnce(&mut BTreeMap<i64, Option<bool>>),
) -> Vec<String> {    let admin_url = comicpile_roll_service::test_support::process_admin_url();
    let client = connect(&admin_url).await;
    client.batch_execute("BEGIN").await.unwrap();
    client.batch_execute(fixture_sql).await.unwrap();
    let catalog = load_catalog(&client).await.expect("load catalog");
    let mut states: BTreeMap<i64, Option<bool>> = legacy_issues(&catalog)
        .into_iter()
        .map(|issue| (issue, Some(true)))
        .collect();
    configure(&mut states);
    let violations = evaluate(&catalog, &states);
    client.batch_execute("ROLLBACK").await.unwrap();
    violations
}

#[tokio::test]
async fn unmarked_jsonb_column_fails_the_guard() {
    let violations = fixture_violations(
        "CREATE TABLE public.schema_guard_json_fixture ( \
             id integer PRIMARY KEY, \
             payload jsonb\
         );",
        &[],
    )
    .await;
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_json_fixture.payload")
            && violations[0].contains("jsonb")
            && violations[0].contains("R1"),
        "{violations:#?}"
    );
}

#[tokio::test]
async fn unconstrained_foo_id_column_fails_the_guard() {
    let violations = fixture_violations(
        "CREATE TABLE public.schema_guard_id_fixture ( \
             id integer PRIMARY KEY, \
             foo_id integer\
         );",
        &[],
    )
    .await;
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_id_fixture.foo_id")
            && violations[0].contains("no FK")
            && violations[0].contains("R2"),
        "{violations:#?}"
    );
}

#[tokio::test]
async fn unindexed_foreign_key_fails_the_guard() {
    let violations = fixture_violations(
        "CREATE TABLE public.schema_guard_fk_parent_fixture ( \
             id integer PRIMARY KEY\
         ); \
         CREATE TABLE public.schema_guard_fk_child_fixture ( \
             id integer PRIMARY KEY, \
             parent_id integer REFERENCES public.schema_guard_fk_parent_fixture(id) \
                 ON DELETE CASCADE\
         );",
        &[],
    )
    .await;
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_fk_child_fixture(parent_id)")
            && violations[0].contains("schema_guard_fk_child_fixture_parent_id_fkey")
            && violations[0].contains("R3"),
        "{violations:#?}"
    );
}

#[tokio::test]
async fn retired_id_comment_passes_the_guard() {
    let violations = fixture_violations(
        "CREATE TABLE public.schema_guard_retired_fixture ( \
             id integer PRIMARY KEY, \
             old_session_id integer\
         ); \
         COMMENT ON COLUMN public.schema_guard_retired_fixture.old_session_id \
             IS 'retired-id';",
        &[],
    )
    .await;
    assert!(violations.is_empty(), "{violations:#?}");
}

#[tokio::test]
async fn legacy_comment_on_closed_issue_fails_the_guard() {
    // #7588 is closed; a marker naming it must fail even though it would
    // otherwise exempt the jsonb column from R1.
    let violations = fixture_violations(
        "CREATE TABLE public.schema_guard_closed_fixture ( \
             id integer PRIMARY KEY, \
             payload jsonb\
         ); \
         COMMENT ON COLUMN public.schema_guard_closed_fixture.payload \
             IS 'legacy: #7588';",
        &[7588],
    )
    .await;
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_closed_fixture.payload")
            && violations[0].contains("closed issue")
            && violations[0].contains("#7588"),
        "{violations:#?}"
    );
}

#[tokio::test]
async fn unavailable_github_lookup_skips_only_the_closed_issue_rule() {
    // Retained from the live-lookup era as the R1 independence fixture: an
    // unmarked jsonb column fails on its own, and (now fail-closed) the
    // unresolved legacy markers on the schema add their own violations.
    let violations = fixture_violations_with(
        "CREATE TABLE public.schema_guard_unavailable_fixture ( \
             id integer PRIMARY KEY, \
             payload jsonb\
         );",
        |states| {
            for state in states.values_mut() {
                *state = None;
            }
        },
    )
    .await;
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains("public.schema_guard_unavailable_fixture.payload")
                && violation.contains("R1")),
        "{violations:#?}"
    );
    assert!(
        violations
            .iter()
            .all(|violation| !violation.contains("closed issue")),
        "an unresolved marker is never reported as a closed issue: {violations:#?}"
    );
}
