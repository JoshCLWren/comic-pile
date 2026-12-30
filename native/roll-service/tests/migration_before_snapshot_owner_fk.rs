#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8309 criterion: the orphan-refusal guard inside
//! `U1797958347__fk_global_cbl_snapshot_owner.sql` must refuse unprovable
//! snapshot owners with the reported count and leave every row unchanged.
//!
//! The guard runs *before* the user FK exists, so the canonical schema (which
//! already has the constraint) cannot reproduce the case it protects: a
//! snapshot whose `user_id` has no `users` row. This file is therefore its own
//! test binary pinned to the schema immediately before `U1797958347`
//! (`test_support::canonical_schema::pin_before_migration`), so a regression
//! that removes or weakens the guard fails here even though the FK keeps
//! refusing new orphans.
//!
//! The two tests cannot share a database (the pin is process-wide and the
//! ledger below changes the schema), and each runs in its own process under
//! `cargo test`/`cargo-nextest`, so a single test in this binary is the
//! invariant the harness asserts.

use comicpile_roll_service::{config::Config, db, test_support, AppState};
use std::sync::Arc;

/// The migration under test. Its guard is reproduced verbatim below; the test
/// asserts the file still holds that exact guard so the copy cannot drift.
const MIGRATION: &str = include_str!("../../migrate/migrations/U1797958347__fk_global_cbl_snapshot_owner.sql");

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

/// Open the pre-FK schema with two readers, two lists and two snapshots:
/// one owner that resolves, and one genuinely unrecoverable orphan.
async fn pre_fk_database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    test_support::canonical_schema::pin_before_migration(1_797_958_347);
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn seed(state: &Arc<AppState>) -> tokio_postgres::Client {
    let conn = db::checkout(state).await.expect("connection");
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES
            (830901, 'snapshot-owner-8309', NOW()),
            (830902, 'list-owner-8309', NOW()),
            (830903, 'recovered-owner-8309', NOW());
        INSERT INTO custom_cbl_lists
            (id, user_id, name, description, created_at, updated_at, mode,
             overlap_decisions_updated_at)
        VALUES
            (830911, 830901, 'list-830911', NULL, NOW(), NOW(), 'loose', NOW()),
            (830912, 830902, 'list-830912', NULL, NOW(), NOW(), 'loose', NOW()),
            (830913, 830903, 'list-830913', NULL, NOW(), NOW(), 'loose', NOW());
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
                'source_content_hash', NULL, 'entries', '[]'::jsonb)),
            (830913, 830999, 'def-8309-recoverable', jsonb_build_object(
                'custom_cbl_list_id', 830913, 'user_id', 830903,
                'name', 'list-830913', 'description', NULL, 'mode', 'loose',
                'source_cbl_source_list_id', NULL, 'source_revision_sha', NULL,
                'source_content_hash', NULL, 'entries', '[]'::jsonb));
        "#,
    )
    .await
    .expect("seed readers, lists, and snapshots");
    conn
}

/// Snapshot owners as `(custom_cbl_list_id, user_id, typed user_id)`.
async fn owners(conn: &tokio_postgres::Client) -> Vec<(i32, i32, i32)> {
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

/// The `DECLARE`…`END $$;` block of the landed migration, verbatim.
fn landed_guard() -> &'static str {
    let start = MIGRATION
        .find("DO $$")
        .expect("the migration must still guard orphan owners with a DO block");
    let end = MIGRATION
        .find("END;\n$$;")
        .expect("the guard block must still be terminated");
    &MIGRATION[start..end + "END;\n$$;".len()]
}

/// Run one statement batch in its own transaction and roll it back, so the
/// caller observes exactly what a refused migration leaves behind.
async fn rolled_back(conn: &tokio_postgres::Client, sql: &str) -> Result<(), String> {
    conn.batch_execute("BEGIN")
        .await
        .expect("open transaction");
    let outcome = conn.batch_execute(sql).await.map_err(|error| {
        error
            .as_db_error()
            .map_or_else(|| error.to_string(), |db_error| db_error.message().to_owned())
    });
    conn.batch_execute("ROLLBACK")
        .await
        .expect("roll back");
    outcome
}

#[tokio::test]
async fn migration_refuses_an_unprovable_orphan_owner_and_changes_no_rows() {
    let (state, _guard) = pre_fk_database().await;
    let conn = seed(&state).await;

    // The pre-FK schema: `user_id` has no foreign key yet, so the orphan rows
    // below are exactly the invalid state the guard has to police.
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
        "only the unprovable snapshot may remain orphaned before the guard"
    );

    // The landing guard, unchanged. 830913 is recoverable (its typed user_id
    // matches its live list owner and that reader exists), so it is repaired to
    // 830903; 830912 is not, so the migration must refuse and change nothing.
    let failure = rolled_back(&conn, landed_guard())
        .await
        .expect_err("the guard must refuse an unprovable orphan owner");
    assert_eq!(
        failure,
        "#7598: 1 global CBL snapshot owner(s) cannot be recovered from matching \
         historical and live list owners; refusing to discard or reassign history",
        "the refusal must report the exact orphan count"
    );
    assert_eq!(
        owners(&conn).await,
        before,
        "a refused migration must leave every snapshot owner unchanged"
    );
    let typed: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM global_cbl_migration_snapshot_fields",
            &[],
        )
        .await
        .expect("count typed snapshots")
        .get(0);
    assert_eq!(typed, 2, "the refused guard must not copy snapshot rows");

    // Same guard, same data, once the orphan's identity is provable again: it
    // repairs the owner instead of discarding history, and then the FK applies.
    conn.execute(
        "UPDATE global_cbl_migration_snapshots SET user_id = 830902 \
         WHERE custom_cbl_list_id = 830912",
        &[],
    )
    .await
    .expect("make the second orphan provable from its typed field and live list");
    let migration_tail = &MIGRATION[landed_guard().len()..];
    conn.batch_execute(landed_guard())
        .await
        .expect("the guard must accept recoverable owners");
    conn.batch_execute(migration_tail)
        .await
        .expect("the index and FK must apply once no orphan remains");
    let constraint = conn
        .query_one(
            "SELECT confdeltype::text FROM pg_constraint \
             WHERE conname = 'global_cbl_migration_snapshots_user_id_fkey' \
               AND conrelid = 'public.global_cbl_migration_snapshots'::regclass",
            &[],
        )
        .await
        .expect("the user FK must now exist")
        .get::<_, String>(0);
    assert_eq!(constraint, "c", "the landed FK still cascades on owner delete");
}
