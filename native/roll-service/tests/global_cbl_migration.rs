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

/// Admin connection used only to re-run the idempotent migration SQL.
/// The DML-only test role deliberately cannot issue schema DDL.
async fn admin_connection() -> deadpool_postgres::Object {
    let url = test_support::process_admin_url();
    let state = AppState::new(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("1".into()),
            _ => None,
        })
        .unwrap(),
    )
    .unwrap();
    state.pool.get().await.unwrap()
}

#[tokio::test]
async fn global_cbl_definition_schema_exists_and_backfill_is_idempotent() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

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

    // Seed users/issues/source catalog.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES
          (1, 'owner', 'owner@example.com', 'hash', NOW()),
          (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES
          (100, 1, 'T1', 'Comic', 0, 1, 'active', NOW(), 2),
          (101, 2, 'T2', 'Comic', 0, 1, 'active', NOW(), 2);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES
          (1000, 100, '1', 1, 'unread', NULL, NOW()),
          (1001, 100, '2', 2, 'unread', NULL, NOW()),
          (1002, 101, '1', 1, 'unread', NULL, NOW());
        INSERT INTO public.cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (10, 'JoshCLWren/CBL-ReadingLists', 'rev-a', NOW(), NOW(), NOW());
        INSERT INTO public.cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES
          (500, 10, 'Marvel/X.cbl', 'X Event', 2, 'hash-x', 'rev-a', TRUE, NOW(), NOW()),
          (501, 10, 'Marvel/Y.cbl', 'Y Event', 1, 'hash-y', 'rev-a', TRUE, NOW(), NOW());
        INSERT INTO public.external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (9001, 'comicvine', 'issue', 'cv-9001', '{}'::json, NOW(), NOW()),
          (9002, 'comicvine', 'series', 'cv-s-9002', '{}'::json, NOW(), NOW());
        -- Confirmed issue identity that the shared definition entry must reuse.
        INSERT INTO public.issue_external_identity_mappings
          (id, issue_id, external_identity_id, status, evidence_source, confidence,
           created_at, updated_at, evidence_json)
        VALUES
          (9500, 1000, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
        INSERT INTO public.cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year, publication_year,
           external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (7001, 500, 1, 'X-Men', '1', 2019, 2019, 9001, 9002, NOW()),
          (7002, 500, 2, 'X-Men', '2', 2019, 2019, NULL, 9002, NOW());
        "#,
    )
    .await
    .unwrap();

    // Legacy lists.
    // Case A: same source identity (source_list 500) - user 2 inserted first, user 1 second.
    // Case B: same name as A's display but different authored adaptation (no source) and different entries.
    // Case C: same name as B but intentionally different adaptation (different mode/entries) no source.
    conn.batch_execute(
        r#"
        INSERT INTO public.custom_cbl_lists (id, user_id, name, description, created_at, updated_at, mode)
        VALUES
          (200, 2, 'X Event', 'user2 copy', NOW(), NOW(), 'loose'),
          (201, 1, 'X Event', 'user1 authority', NOW(), NOW(), 'loose'),
          (202, 2, 'Same Name', 'adaptation A', NOW(), NOW(), 'loose'),
          (203, 2, 'Same Name', 'adaptation B', NOW(), NOW(), 'strict');
        INSERT INTO public.custom_cbl_source_links
          (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, source_content_hash, created_at, updated_at, list_version)
        VALUES
          (300, 2, 500, 200, 'rev-a', 'hash-x', NOW(), NOW(), 1),
          (301, 1, 500, 201, 'rev-a', 'hash-x', NOW(), NOW(), 1);
        -- list 200 entries (user2, same source) - includes personal skipped state which must NOT leak.
        INSERT INTO public.custom_cbl_entries
          (id, list_id, issue_id, "position", created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES
          (4000, 200, 1000, 1, NOW(), false, '[]'::json, 'none', true),
          (4001, 200, 1001, 2, NOW(), true, '[1000]'::json, 'after_previous', false);
        -- list 201 entries (user1 authority) - exact authored sequence/gates/checkpoints.
        INSERT INTO public.custom_cbl_entries
          (id, list_id, issue_id, "position", created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES
          (4010, 201, 1000, 1, NOW(), false, '[]'::json, 'none', false),
          (4011, 201, 1001, 2, NOW(), true, '[1000]'::json, 'after_previous', false);
        -- list 202/203 same name but different adaptations.
        INSERT INTO public.custom_cbl_entries
          (id, list_id, issue_id, "position", created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES
          (4020, 202, 1000, 1, NOW(), false, '[]'::json, 'none', false),
          (4030, 203, 1002, 1, NOW(), false, '[]'::json, 'hold', false);
        "#,
    )
    .await
    .unwrap();

    // Re-run the migration SQL as admin: the canonical fixture already applied
    // V12, so this exercises the idempotent DDL and backfill a second time.
    let migration_sql = include_str!("../../migrate/migrations/V12__global_cbl_definitions.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    let def_count: i64 = conn
        .query_one("SELECT count(*) FROM public.global_cbl_definitions", &[])
        .await
        .unwrap()
        .get(0);
    // source_list:500 collapses to 1, list 202 authored, list 203 authored = 3 definitions
    assert_eq!(
        def_count, 3,
        "equivalent source-backed defs must collapse; distinct adaptations must remain separate"
    );

    // User 1 is authority for source_list:500 regardless of insertion order (user2 was inserted first).
    let row = conn
        .query_one(
            "SELECT authority_user_id, authority_custom_cbl_list_id FROM public.global_cbl_definitions WHERE definition_key = 'source_list:500'",
            &[],
        )
        .await
        .unwrap();
    let authority_user_id: i32 = row.get(0);
    let authority_list_id: i32 = row.get(1);
    assert_eq!(authority_user_id, 1, "user 1 must be authority");
    assert_eq!(authority_list_id, 201, "user 1 list must be authority");

    // Exact authored sequence/mode/checkpoints/gates preserved from authority list,
    // and the confirmed external identity mapping is reused for the shared entry.
    let entries: Vec<(i32, i32, Option<i32>, bool, String, String)> = conn
        .query(
            "SELECT e.\"position\", e.issue_id, e.external_issue_identity_id, e.is_checkpoint, e.checkpoint_target_issue_ids::text, e.gate::text \
             FROM public.global_cbl_definition_entries e \
             JOIN public.global_cbl_definitions d ON d.id = e.definition_id \
             WHERE d.definition_key = 'source_list:500' ORDER BY e.\"position\"",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|r| {
            (
                r.get(0),
                r.get(1),
                r.get(2),
                r.get(3),
                r.get(4),
                r.get(5),
            )
        })
        .collect();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        entries[0],
        (
            1,
            1000,
            Some(9001),
            false,
            "[]".to_string(),
            "none".to_string()
        )
    );
    assert_eq!(entries[1].0, 2);
    assert_eq!(entries[1].1, 1001);
    assert_eq!(
        entries[1].2, None,
        "unmapped issue keeps no fabricated canonical identity"
    );
    assert!(entries[1].3);
    assert_eq!(entries[1].5, "after_previous");

    // No personal state copied into shared definition entries (no skipped column exists).
    let has_skipped: bool = conn
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_schema='public' AND table_name='global_cbl_definition_entries' AND column_name='skipped')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !has_skipped,
        "shared definition entries must not contain personal skipped state"
    );

    // Distinct same-name lists stay separate.
    let same_name_defs: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions WHERE name = 'Same Name'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        same_name_defs, 2,
        "distinct same-name adaptations must remain separate"
    );

    // Adoptions exist for every legacy list (both collapsed lists adopted).
    let adoption_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_adoptions",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoption_count, 4);
    let collapsed_adoptions: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_adoptions a \
             JOIN public.global_cbl_definitions d ON d.id=a.definition_id \
             WHERE d.definition_key='source_list:500'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        collapsed_adoptions, 2,
        "both legacy lists remain as personal adoptions"
    );

    // Source link preserved.
    let source_links: i64 = conn
        .query_one("SELECT count(*) FROM public.global_cbl_definition_source_links WHERE cbl_source_list_id=500", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(source_links, 1);

    // Conflict recorded for losing list.
    let conflicts: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_conflicts WHERE losing_custom_cbl_list_id=200",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflicts, 1);

    // Snapshots for every legacy list.
    let snapshots: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_migration_snapshots",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(snapshots, 4);

    // Unresolved source entry (no external_issue_identity_id) preserved as durable evidence.
    let unresolved: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references WHERE series_name='X-Men' AND issue_number='2'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        unresolved, 1,
        "unresolved issue reference must keep durable evidence"
    );

    // Legacy rows remain intact.
    let legacy_lists: i64 = conn
        .query_one("SELECT count(*) FROM public.custom_cbl_lists", &[])
        .await
        .unwrap()
        .get(0);
    let legacy_entries: i64 = conn
        .query_one("SELECT count(*) FROM public.custom_cbl_entries", &[])
        .await
        .unwrap()
        .get(0);
    let legacy_links: i64 = conn
        .query_one("SELECT count(*) FROM public.custom_cbl_source_links", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(legacy_lists, 4);
    assert_eq!(legacy_entries, 6);
    assert_eq!(legacy_links, 2);

    // Rerun backfill again - no duplicates.
    admin.batch_execute(migration_sql).await.unwrap();
    let def_count2: i64 = conn
        .query_one("SELECT count(*) FROM public.global_cbl_definitions", &[])
        .await
        .unwrap()
        .get(0);
    let entry_count2: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_entries",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let link_count2: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_source_links",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let adoption_count2: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_adoptions",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let snapshot_count2: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_migration_snapshots",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let unresolved2: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(def_count2, def_count);
    assert_eq!(adoption_count2, adoption_count);
    assert_eq!(snapshot_count2, snapshots);
    assert_eq!(link_count2, source_links);
    assert_eq!(unresolved2, unresolved);
    // entries: 2 (collapsed def) + 1 + 1 = 4
    assert_eq!(entry_count2, 4);
}

#[tokio::test]
async fn backfill_authority_falls_back_deterministically_without_user_1() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES
          (9101, 'u9101', 'u9101@example.com', 'hash', NOW()),
          (9102, 'u9102', 'u9102@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (9100, 9101, 'T', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES (9100, 9100, '1', 1, 'unread', NULL, NOW());
        -- Equivalent authored definitions, user 2 inserted before user 1.
        INSERT INTO public.custom_cbl_lists (id, user_id, name, description, created_at, updated_at, mode)
        VALUES
          (9200, 9102, 'F', 'same', NOW(), NOW(), 'loose'),
          (9201, 9101, 'F', 'same', NOW(), NOW(), 'loose');
        INSERT INTO public.custom_cbl_entries
          (id, list_id, issue_id, "position", created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES
          (9400, 9200, 9100, 1, NOW(), false, '[]'::json, 'none', true),
          (9401, 9201, 9100, 1, NOW(), false, '[]'::json, 'none', false);
        "#,
    )
    .await
    .unwrap();

    let migration_sql = include_str!("../../migrate/migrations/V12__global_cbl_definitions.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    let defs: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions WHERE name='F'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(defs, 1, "equivalent authored definitions must collapse");

    let row = conn
        .query_one(
            "SELECT authority_user_id, authority_custom_cbl_list_id FROM public.global_cbl_definitions WHERE name='F'",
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

    // Rerun keeps definitions, entries, links and adoptions stable.
    admin.batch_execute(migration_sql).await.unwrap();
    let adoptions: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_adoptions WHERE custom_cbl_list_id IN (9200, 9201)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(adoptions, 2);
}

/// A shared definition must never block a reader from deleting their own thread
/// or issue. The local link clears and the canonical external identity survives.
#[tokio::test]
async fn deleting_owner_thread_keeps_definition_and_clears_local_link() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (880001, 'del', 'del@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (880100, 880001, 'T', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES (8801000, 880100, '1', 1, 'unread', NULL, NOW());
        INSERT INTO public.external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (8809001, 'comicvine', 'issue', 'cv-8809001', '{}'::json, NOW(), NOW());
        INSERT INTO public.issue_external_identity_mappings
          (id, issue_id, external_identity_id, status, evidence_source, confidence,
           created_at, updated_at, evidence_json)
        VALUES (8809500, 8801000, 8809001, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
        INSERT INTO public.custom_cbl_lists (id, user_id, name, description, created_at, updated_at, mode)
        VALUES (880200, 880001, 'Deletable', 'd', NOW(), NOW(), 'loose');
        INSERT INTO public.custom_cbl_entries
          (id, list_id, issue_id, "position", created_at, is_checkpoint, checkpoint_target_issue_ids, gate, skipped)
        VALUES (8804000, 880200, 8801000, 1, NOW(), false, '[]'::json, 'none', false);
        "#,
    )
    .await
    .unwrap();

    let migration_sql = include_str!("../../migrate/migrations/V12__global_cbl_definitions.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    conn.execute("DELETE FROM public.threads WHERE id = 880100", &[])
        .await
        .expect("deleting the owner's own thread must not be blocked by a shared definition");

    let threads: i64 = conn
        .query_one("SELECT count(*) FROM public.threads WHERE id = 880100", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 0);
    let issues: i64 = conn
        .query_one("SELECT count(*) FROM public.issues WHERE id = 8801000", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(issues, 0);

    let row = conn
        .query_one(
            "SELECT e.issue_id, e.external_issue_identity_id \
             FROM public.global_cbl_definition_entries e \
             JOIN public.global_cbl_definitions d ON d.id = e.definition_id \
             WHERE d.name = 'Deletable'",
            &[],
        )
        .await
        .unwrap();
    let issue_id: Option<i32> = row.get(0);
    let external: Option<i32> = row.get(1);
    assert_eq!(issue_id, None, "deleted local issue link must clear");
    assert_eq!(
        external,
        Some(8809001),
        "canonical external identity must survive the local delete"
    );
}
