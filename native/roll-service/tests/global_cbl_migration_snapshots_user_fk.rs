#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8309: `global_cbl_migration_snapshots.user_id` is a real foreign key.
//!
//! The constraint itself landed in #7833
//! (`U1797958347__fk_global_cbl_snapshot_owner.sql`): orphan owners that could
//! not be proven from the typed snapshot and its still-linked list refused
//! the migration with a reported count and no rows changed, and the column
//! gained a leading index plus `ON DELETE CASCADE` because the snapshot is
//! reader-owned history, not the shared definition. This test pins the
//! resulting schema behavior so the FK cannot silently regress to a fake id:
//! the catalog carries the constraint and its leading index with no stale
//! legacy marker, an orphan owner is refused with no row written, and
//! deleting the owner cascades the snapshot while leaving an unrelated list
//! in place.
//!
//! The migration's own orphan-refusal guard runs before the constraint
//! exists, so it cannot be exercised against the canonical schema. That path
//! lives in `historical/migration_before_snapshot_owner_fk.rs`, a single-test
//! binary pinned to the pre-`U1797958347` schema (see
//! `test_support::canonical_schema::pin_before_migration`).

use comicpile_roll_service::{db, test_support};

#[tokio::test]
async fn orphan_owner_is_refused_and_owner_delete_cascades_snapshot() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // The list belongs to a different reader than the snapshot owner, so the
    // snapshot can only disappear through the user FK, not the list FK.
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES
            (830901, 'snapshot-owner-8309', NOW()),
            (830902, 'list-owner-8309', NOW());
        INSERT INTO custom_cbl_lists
            (id, user_id, name, description, created_at, updated_at, mode,
             overlap_decisions_updated_at)
        VALUES
            (830911, 830902, 'list-830911', NULL, NOW(), NOW(), 'loose', NOW()),
            (830912, 830902, 'list-830912', NULL, NOW(), NOW(), 'loose', NOW());
        INSERT INTO global_cbl_migration_snapshots
            (custom_cbl_list_id, user_id, definition_key)
        VALUES (830911, 830901, 'def-8309');
        "#,
    )
    .await
    .expect("seed owner, list owner, lists, and snapshot");

    // Catalog proof: a real FK to users with ON DELETE CASCADE ('c').
    let constraint = conn
        .query_one(
            "SELECT confdeltype::text FROM pg_constraint \
             WHERE conname = 'global_cbl_migration_snapshots_user_id_fkey' \
               AND conrelid = 'public.global_cbl_migration_snapshots'::regclass \
               AND confrelid = 'public.users'::regclass",
            &[],
        )
        .await
        .expect("user FK constraint must exist");
    assert_eq!(constraint.get::<_, String>(0), "c", "ON DELETE CASCADE");

    // A leading index on the FK column (ADR R3).
    let index_def: String = conn
        .query_one(
            "SELECT indexdef FROM pg_indexes \
             WHERE schemaname = 'public' \
               AND indexname = 'ix_global_cbl_migration_snapshots_user_id'",
            &[],
        )
        .await
        .expect("leading user_id index must exist")
        .get(0);
    assert!(
        index_def.contains("(user_id)"),
        "index must lead with user_id: {index_def}"
    );

    // The stale legacy marker is gone: the column carries no comment.
    let comment: Option<String> = conn
        .query_one(
            "SELECT col_description('public.global_cbl_migration_snapshots'::regclass, \
                    ordinal_position) \
             FROM information_schema.columns \
             WHERE table_schema = 'public' \
               AND table_name = 'global_cbl_migration_snapshots' \
               AND column_name = 'user_id'",
            &[],
        )
        .await
        .expect("user_id column comment probe")
        .get(0);
    assert_eq!(
        comment, None,
        "the user_id column must carry no stale legacy marker"
    );

    // Orphan owner: refused by the FK, and no row is written.
    let orphan_err = conn
        .execute(
            "INSERT INTO global_cbl_migration_snapshots \
                 (custom_cbl_list_id, user_id, definition_key) \
             VALUES (830912, 830999, 'def-8309-orphan')",
            &[],
        )
        .await
        .expect_err("orphan user_id must be refused");
    let db_error = orphan_err
        .as_db_error()
        .expect("orphan refusal must be a database error");
    assert_eq!(
        db_error.code().map(|code| code.code()),
        Some("23503"),
        "orphan refusal must be a foreign-key violation: {orphan_err:?}"
    );
    assert_eq!(
        db_error.constraint(),
        Some("global_cbl_migration_snapshots_user_id_fkey"),
        "the user_id foreign key must be the constraint that refuses the orphan"
    );
    let snapshots: i64 = conn
        .query_one("SELECT COUNT(*) FROM global_cbl_migration_snapshots", &[])
        .await
        .expect("count snapshots after orphan refusal")
        .get(0);
    assert_eq!(snapshots, 1, "orphan refusal must leave rows unchanged");

    // Deleting the snapshot owner cascades the snapshot; the other reader's
    // lists survive.
    conn.execute("DELETE FROM users WHERE id = 830901", &[])
        .await
        .expect("delete snapshot owner");
    let snapshots: i64 = conn
        .query_one("SELECT COUNT(*) FROM global_cbl_migration_snapshots", &[])
        .await
        .expect("count snapshots after owner delete")
        .get(0);
    assert_eq!(snapshots, 0, "owner delete must cascade the snapshot");
    let lists: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM custom_cbl_lists WHERE id IN (830911, 830912)",
            &[],
        )
        .await
        .expect("count lists after owner delete")
        .get(0);
    assert_eq!(lists, 2, "unrelated reader's lists must survive");
}
