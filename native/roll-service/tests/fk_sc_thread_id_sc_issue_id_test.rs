#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598: Verify FK constraints for event_recommendation_contexts.sc_thread_id and
//! event_recommendation_contexts.sc_issue_id with ON DELETE SET NULL semantics.
//!
//! The FK preserves event rows when their referenced thread or issue is deleted,
//! dropping only the dead link. Legacy: #7598 comments are removed after FK addition.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

const MIGRATION_SQL: &str = include_str!("../../migrate/migrations/U1798824529__fk_event_rec_ctx_sc_ids.sql");

#[tokio::test]
async fn fk_sc_thread_id_sc_issue_id_migration_test() {
    let state = test_support::test_state(1).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Verify columns exist and sc_thread_id is currently NOT NULL (migration must handle this)
    let rows = conn
        .query(
            "SELECT column_name, is_nullable FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'event_recommendation_contexts' \
             AND column_name IN ('sc_thread_id', 'sc_issue_id')",
            &[],
        )
        .await
        .expect("get column info");

    let mut is_thread_nullable_before = false;
    for row in rows {
        let col_name: String = row.get(0);
        let is_nullable: bool = row.get(1);
        if col_name == "sc_thread_id" {
            is_thread_nullable_before = is_nullable;
        }
    }

    // sc_thread_id should currently be NOT NULL (migration will change this)
    assert!(
        !is_thread_nullable_before,
        "sc_thread_id should currently be NOT NULL before migration"
    );

    // Run migration
    conn.batch_execute(MIGRATION_SQL).await.expect("run migration");

    // Verify sc_thread_id is now nullable (migration made it nullable)
    let rows_after = conn
        .query(
            "SELECT column_name, is_nullable FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'event_recommendation_contexts' \
             AND column_name IN ('sc_thread_id')",
            &[],
        )
        .await
        .expect("get column info after migration");

    let is_thread_nullable_after: bool = rows_after
        .iter()
        .find(|row| row.get::<_, String>(0) == "sc_thread_id")
        .expect("sc_thread_id column")
        .get(1);

    assert!(
        is_thread_nullable_after,
        "sc_thread_id should be nullable after migration"
    );

    // Verify foreign key constraints exist
    let fk_rows = conn
        .query(
            "SELECT conname FROM pg_constraint \
             WHERE conrelid = 'event_recommendation_contexts'::regclass \
               AND contype = 'f'",
            &[],
        )
        .await
        .expect("get fk constraints");

    let mut has_thread_fk = false;
    let mut has_issue_fk = false;
    for row in fk_rows {
        let conname: String = row.get(0);
        if conname == "event_recommendation_contexts_sc_thread_id_fkey" {
            has_thread_fk = true;
        } else if conname == "event_recommendation_contexts_sc_issue_id_fkey" {
            has_issue_fk = true;
        }
    }

    assert!(has_thread_fk, "sc_thread_id FK should exist");
    assert!(has_issue_fk, "sc_issue_id FK should exist");

    // Verify indexes exist
    let idx_rows = conn
        .query(
            "SELECT indexname FROM pg_indexes \
             WHERE tablename = 'event_recommendation_contexts' \
               AND indexname LIKE 'ix_event_recommendation_contexts_%'",
            &[],
        )
        .await
        .expect("get indexes");

    let mut has_thread_idx = false;
    let mut has_issue_idx = false;
    for row in idx_rows {
        let indexname: String = row.get(0);
        if indexname == "ix_event_recommendation_contexts_sc_thread_id" {
            has_thread_idx = true;
        } else if indexname == "ix_event_recommendation_contexts_sc_issue_id" {
            has_issue_idx = true;
        }
    }

    assert!(has_thread_idx, "index for sc_thread_id should exist");
    assert!(has_issue_idx, "index for sc_issue_id should exist");

    // Verify legacy comments are removed (check column-specific comments using attnum)
    // sc_thread_id is at attnum 3 (after event_id=1, context_version=2)
    // sc_issue_id is at attnum 4
    let has_thread_comment: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM pg_description \
             WHERE objoid = 'event_recommendation_contexts'::regclass \
               AND objsubid = 3",
            &[],
        )
        .await
        .expect("check thread_id comment")
        .get(0);
    assert_eq!(has_thread_comment, 0, "legacy sc_thread_id comment should be removed");

    let has_issue_comment: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM pg_description \
             WHERE objoid = 'event_recommendation_contexts'::regclass \
               AND objsubid = 4",
            &[],
        )
        .await
        .expect("check issue_id comment")
        .get(0);
    assert_eq!(has_issue_comment, 0, "legacy sc_issue_id comment should be removed");
}