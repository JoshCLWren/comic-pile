#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8309 criterion: the orphan-refusal guard inside
//! `U1797958347__fk_global_cbl_snapshot_owner.sql` must refuse unprovable
//! snapshot owners with the reported count and leave every row unchanged.
//!
//! The guard runs *before* the user FK exists, so the canonical test schema
//! (which already has the constraint) can never reproduce the case it
//! protects: a snapshot whose `user_id` has no `users` row. This file lives under
//! `tests/historical/` as its own test binary (the suite gatherer only
//! collects top-level `tests/*.rs`), pinned to the schema immediately before
//! `U1797958347` (`test_support::canonical_schema::pin_before_migration`), and
//! it runs the migration's own guard text against that schema. A regression
//! that removes or weakens the guard fails here even though the FK keeps
//! refusing new orphans.
//!
//! The pin is process-wide, so adding a second test to this file (or any other
//! database test to this binary) would race it. Keep this file single-test.

use comicpile_roll_service::{config::Config, db, test_support, AppState};
use std::sync::Arc;

/// The migration under test, compiled in so the guard is read from the landed
/// SQL rather than copied by hand.
const MIGRATION: &str =
    include_str!("../../../migrate/migrations/U1797958347__fk_global_cbl_snapshot_owner.sql");

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("5000".into()),
            _ => None,
        })
        .expect("canonical test config"),
    ))
}

/// The migration's `DO $$ … END; $$;` orphan-refusal guard, verbatim.
fn landed_guard() -> &'static str {
    let start = MIGRATION
        .find("DO $$")
        .expect("the migration must still guard orphan owners with a DO block");
    let end = MIGRATION
        .find("END;\n$$;")
        .expect("the guard block must still be terminated")
        + "END;\n$$;".len();
    &MIGRATION[start..end]
}

/// Snapshot owners as `(custom_cbl_list_id, user_id, typed user_id)`.
async fn owners(conn: &deadpool_postgres::Object) -> Vec<(i32, i32, i32)> {
    conn.query(
        "SELECT s.custom_cbl_list_id, s.user_id, \
                (SELECT f.user_id FROM global_cbl_migration_snapshot_fields f \
                 WHERE f.snapshot_id = s.id) \
         FROM global_cbl_migration_snapshots s ORDER BY s.custom_cbl_list_id",
        &[],
    )
    .await
    .expect("read snapshot owners")
    .iter()
    .map(|row| (row.get(0), row.get(1), row.get(2)))
    .collect()
}

/// Run one statement batch in its own transaction and roll it back, so the
/// caller observes exactly what a refused migration leaves behind.
async fn rolled_back(conn: &deadpool_postgres::Object, sql: &str) -> Result<(), String> {
    conn.batch_execute("BEGIN").await.expect("open transaction");
    let outcome = conn.batch_execute(sql).await.map_err(|error| {
        error.as_db_error().map_or_else(
            || error.to_string(),
            |db_error| db_error.message().to_owned(),
        )
    });
    conn.batch_execute("ROLLBACK").await.expect("roll back");
    outcome
}

#[tokio::test]
async fn migration_refuses_an_unprovable_orphan_owner_and_changes_no_rows() {
    test_support::canonical_schema::pin_before_migration(1_797_958_347);
    let url = test_support::database_url().await;
    let state = state(&url);
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Only columns that exist before `U1797958347`: readers, their lists, and
    // the snapshot rows themselves. The typed field rows come from the
    // schema's own copy trigger exactly as the landed migration expects, so the
    // fixture never depends on a later migration's shapes.
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES
            (830901, 'snapshot-owner-8309', NOW()),
            (830902, 'list-owner-8309', NOW());
        INSERT INTO custom_cbl_lists
            (id, user_id, name, description, created_at, updated_at, mode,
             overlap_decisions_updated_at)
        VALUES
            (830911, 830901, 'list-830911', NULL, NOW(), NOW(), 'loose', NOW()),
            (830912, 830902, 'list-830912', NULL, NOW(), NOW(), 'loose', NOW());
        INSERT INTO global_cbl_migration_snapshots
            (custom_cbl_list_id, user_id, definition_key, snapshot_json)
        VALUES
            (830911, 830901, 'def-8309-valid', jsonb_build_object(
                'custom_cbl_list_id', 830911, 'user_id', 830901,
                'name', 'list-830911', 'description', NULL, 'mode', 'loose',
                'source_cbl_source_list_id', NULL, 'source_revision_sha', NULL,
                'source_content_hash', NULL, 'entries', '[]'::jsonb)),
            (830912, 830999, 'def-8309-unprovable', jsonb_build_object(
                'custom_cbl_list_id', 830912, 'user_id', 830999,
                'name', 'list-830912', 'description', NULL, 'mode', 'loose',
                'source_cbl_source_list_id', NULL, 'source_revision_sha', NULL,
                'source_content_hash', NULL, 'entries', '[]'::jsonb));
        "#,
    )
    .await
    .expect("seed readers, lists, and snapshots");

    // The pre-FK schema: `user_id` has no foreign key yet, so the orphan row
    // above is exactly the invalid state the guard has to police.
    let existing_fk: Option<String> = conn
        .query_opt(
            "SELECT conname FROM pg_constraint \
             WHERE conrelid = 'public.global_cbl_migration_snapshots'::regclass \
               AND conname = 'global_cbl_migration_snapshots_user_id_fkey'",
            &[],
        )
        .await
        .expect("probe for the user FK")
        .map(|row| row.get(0));
    assert_eq!(
        existing_fk, None,
        "the historical pin must load the schema before the user FK"
    );

    let before = owners(&conn).await;
    assert_eq!(
        before,
        vec![(830911, 830901, 830901), (830912, 830999, 830999)],
        "one valid owner and one owner that cannot be recovered from its typed \
         field plus its still-linked list (whose owner is 830902)"
    );

    // The landed guard, unchanged. 830912's typed user_id (830999) does not
    // match its live list owner, so the migration must refuse and change
    // nothing at all.
    let failure = rolled_back(&conn, landed_guard())
        .await
        .expect_err("the guard must refuse an unprovable orphan owner");
    assert_eq!(
        failure,
        "#7598: 1 global CBL snapshot owner(s) cannot be recovered from matching historical and live list owners; refusing to discard or reassign history",
        "the refusal must report the exact orphan count"
    );
    assert_eq!(
        owners(&conn).await,
        before,
        "a refused migration must leave every snapshot owner unchanged"
    );
    let snapshots: i64 = conn
        .query_one("SELECT COUNT(*) FROM global_cbl_migration_snapshots", &[])
        .await
        .expect("count snapshots after refusal")
        .get(0);
    assert_eq!(
        snapshots, 2,
        "the refused migration must not discard snapshot history"
    );
}
