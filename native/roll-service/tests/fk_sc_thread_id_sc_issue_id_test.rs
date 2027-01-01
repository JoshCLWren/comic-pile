use tokio_postgres::Object;
use comicpile_roll_service::test_support;

const MIGRATION_SQL: &str = include_str!("U1798823412__fk_event_rec_ctx_sc_ids.sql");

#[tokio::test]
async fn fk_sc_thread_id_sc_issue_id_migration_test() {
    let state = test_support::test_state(1).await.expect("test database");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = test_support::checkout(&state).await.expect("connection");

    // Verify sc_thread_id and sc_issue_id columns exist and are nullable
    let rows = conn
        .query(
            "SELECT column_name, is_nullable FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'event_recommendation_contexts' \
             AND column_name IN ('sc_thread_id', 'sc_issue_id')",
            &[],
        )
        .await
        .expect("get column info");

    let mut is_thread_nullable = false;
    let mut is_issue_nullable = false;
    for row in rows {
        let col_name: String = row.get(0);
        let is_nullable: bool = row.get(1);
        if col_name == "sc_thread_id" {
            is_thread_nullable = is_nullable;
        } else if col_name == "sc_issue_id" {
            is_issue_nullable = is_nullable;
        }
    }

    assert!(is_thread_nullable, "sc_thread_id should be nullable");
    assert!(is_issue_nullable, "sc_issue_id should be nullable");

    // Run migration
    conn.batch_execute(MIGRATION_SQL).await.expect("run migration");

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

    // Verify no legacy comments remain
    let comments = conn
        .query(
            "SELECT object_id, comment_name, comment_body FROM information_schema.comments \
             WHERE object_schema = 'public' AND object_name = 'event_recommendation_contexts' \
               AND comment_body ILIKE '%legacy:%'",
            &[],
        )
        .await
        .expect("get comments");

    assert!(comments.is_empty(), "no legacy comments should remain");

    // Clean up test data
    conn.execute("DELETE FROM event_recommendation_contexts WHERE 1=1", &[]).await.unwrap();
}