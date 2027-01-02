#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Schema defaults guard (#7592, part of #7590).
//!
//! Runs against the canonical disposable PostgreSQL schema built from every
//! migration. The guard fails when a base table gains an unmarked `json`/`jsonb`
//! column, an unconstrained `*_id`/`*_ids` column, or a foreign key without a
//! leading-column index. Exemptions are schema comments only: `external-id` for
//! provider ids, `retired-id` for a local id whose target table was removed, and
//! `legacy: #<open issue>` for debt owned by an open issue.
//! A `legacy:` comment that names a closed issue fails the guard so a fix
//! cannot land while its exemption stays behind.
//!
//! The fixture tests prove each failure mode with a scratch table rolled back
//! inside one transaction. The positive test loads the migrated catalog and
//! stubs every real issue open, so it covers the real schema without network
//! calls. Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

#[path = "support/schema_defaults.rs"]
mod schema_defaults;

use schema_defaults::{evaluate, legacy_issues, load_catalog};
use std::collections::BTreeMap;
use tokio_postgres::NoTls;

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
/// `closed_issues`; the positive test stubs every real issue open.
async fn fixture_violations(fixture_sql: &str, closed_issues: &[i64]) -> Vec<String> {
    fixture_violations_with(fixture_sql, |states| {
        for issue in closed_issues {
            states.insert(*issue, Some(false));
        }
    })
    .await
}

/// Like [`fixture_violations`], with a caller hook to change the resolved issue
/// states without any network call.
async fn fixture_violations_with(
    fixture_sql: &str,
    configure: impl FnOnce(&mut BTreeMap<i64, Option<bool>>),
) -> Vec<String> {
    let admin_url = comicpile_roll_service::test_support::process_admin_url();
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
async fn migrated_schema_passes_the_database_defaults_guard() {
    let url = comicpile_roll_service::test_support::database_url().await;
    let client = connect(&url).await;
    let catalog = load_catalog(&client).await.expect("load catalog");
    // Stub every legacy issue open. The closed-issue rule is covered by the
    // fixture test above; this test must not make network calls.
    let states: BTreeMap<i64, Option<bool>> = legacy_issues(&catalog)
        .into_iter()
        .map(|issue| (issue, Some(true)))
        .collect();
    let violations = evaluate(&catalog, &states);
    assert!(
        violations.is_empty(),
        "schema defaults violations:\n{}",
        violations.join("\n")
    );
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
    // No network call: every legacy lookup is unavailable. The unmarked jsonb
    // fixture must still fail R1, and the unavailable lookups must add no
    // closed-issue or unresolved-state violations.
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
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_unavailable_fixture.payload")
            && violations[0].contains("R1"),
        "{violations:#?}"
    );
}
