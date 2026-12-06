#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6287: global CBL definition schema/backfill contract (DB-backed).

use comicpile_roll_service::{config::Config, test_support, AppState};
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

#[tokio::test]
async fn global_cbl_definition_schema_exists_and_backfill_is_idempotent() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();

    // Schema objects exist.
    for table in [
        "global_cbl_definitions",
        "global_cbl_definition_entries",
        "global_cbl_definition_source_links",
        "global_cbl_definition_adoptions",
        "global_cbl_definition_unresolved_references",
        "global_cbl_definition_conflicts",
        "global_cbl_migration_snapshots",
    ] {
        let exists: bool = conn
            .query_one(
                "SELECT to_regclass($1) IS NOT NULL",
                &[&format!("public.{table}")],
            )
            .await
            .unwrap()
            .get(0);
        assert!(exists, "missing table {table}");
    }
    let view_exists: bool = conn
        .query_one(
            "SELECT to_regclass('public.global_cbl_definition_reconciliation_v') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(view_exists, "missing reconciliation view");

    // Seed legacy rows (after migration already ran on empty DB) and rerun backfill.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (9101, 'u9101', 'u9101@example.com', 'hash', NOW()),
               (9102, 'u9102', 'u9102@example.com', 'hash', NOW())
        ON CONFLICT DO NOTHING;
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (9100, 9101, 'T', 'Comic', 0, 1, 'active', NOW(), 1)
        ON CONFLICT DO NOTHING;
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES (9100, 9100, '1', 1, 'unread', NULL, NOW())
        ON CONFLICT DO NOTHING;
        INSERT INTO public.cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (910, 'JoshCLWren/CBL-ReadingLists', 'rev', NOW(), NOW(), NOW())
        ON CONFLICT DO NOTHING;
        INSERT INTO public.cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES (910, 910, 'X.cbl', 'X', 1, 'h', 'rev', TRUE, NOW(), NOW())
        ON CONFLICT DO NOTHING;
        INSERT INTO public.custom_cbl_lists (id, user_id, name, description, created_at, updated_at, mode)
        VALUES (9200, 9102, 'X', NULL, NOW(), NOW(), 'loose'),
               (9201, 9101, 'X', NULL, NOW(), NOW(), 'loose')
        ON CONFLICT DO NOTHING;
        INSERT INTO public.custom_cbl_source_links
          (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, source_content_hash, created_at, updated_at, list_version)
        VALUES (9300, 9102, 910, 9200, 'rev', 'h', NOW(), NOW(), 1),
               (9301, 9101, 910, 9201, 'rev', 'h', NOW(), NOW(), 1)
        ON CONFLICT DO NOTHING;
        INSERT INTO public.custom_cbl_entries
          (id, list_id, issue_id, "position", created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES (9400, 9200, 9100, 1, NOW(), false, '[]'::json, 'none', true),
               (9401, 9201, 9100, 1, NOW(), false, '[]'::json, 'none', false)
        ON CONFLICT DO NOTHING;
        "#,
    )
    .await
    .unwrap();

    let migration_sql = include_str!("../../migrate/migrations/V12__global_cbl_definitions.sql");
    conn.batch_execute(migration_sql).await.unwrap();

    let defs: i64 = conn
        .query_one("SELECT count(*) FROM public.global_cbl_definitions WHERE definition_key='source_list:910'", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(defs, 1, "equivalent source identity must collapse");

    let row = conn
        .query_one(
            "SELECT authority_user_id, authority_custom_cbl_list_id FROM public.global_cbl_definitions WHERE definition_key='source_list:910'",
            &[],
        )
        .await
        .unwrap();
    let authority_user: i32 = row.get(0);
    let authority_list: i32 = row.get(1);
    assert_eq!(
        authority_user, 9101,
        "without user 1 present, lowest user_id wins deterministically"
    );
    assert_eq!(authority_list, 9201);

    // No personal state on shared definition.
    let has_skipped: bool = conn
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_schema='public' AND table_name='global_cbl_definition_entries' AND column_name='skipped')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!has_skipped);

    // Legacy rows intact.
    let legacy: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.custom_cbl_lists WHERE id IN (9200,9201)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(legacy, 2);

    // Rerun backfill - no duplicates.
    conn.batch_execute(migration_sql).await.unwrap();
    let defs2: i64 = conn
        .query_one("SELECT count(*) FROM public.global_cbl_definitions WHERE definition_key='source_list:910'", &[])
        .await
        .unwrap()
        .get(0);
    let adoptions: i64 = conn
        .query_one("SELECT count(*) FROM public.global_cbl_definition_adoptions WHERE custom_cbl_list_id IN (9200,9201)", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(defs2, 1);
    assert_eq!(adoptions, 2);
}
