#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6287: shared CBL definitions must not block a reader from deleting their own
//! thread, issue or Reading List, and provenance must survive where it can.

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
async fn deleting_owner_thread_and_list_keeps_shared_definition() {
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

    // Deleting the owner's own thread must not be blocked. The local issue link
    // clears while the canonical external identity survives.
    conn.execute("DELETE FROM public.threads WHERE id = 880100", &[])
        .await
        .expect("deleting the owner's own thread must not be blocked by a shared definition");
    let entry = conn
        .query_one(
            "SELECT e.issue_id, e.external_issue_identity_id \
             FROM public.global_cbl_definition_entries e \
             JOIN public.global_cbl_definitions d ON d.id = e.definition_id \
             WHERE d.name = 'Deletable'",
            &[],
        )
        .await
        .unwrap();
    let issue_id: Option<i32> = entry.get(0);
    let external: Option<i32> = entry.get(1);
    assert_eq!(issue_id, None, "deleted local issue link must clear");
    assert_eq!(external, Some(8809001), "external identity must survive");

    // Deleting the authority Reading List must also not be blocked. Provenance
    // clears, the shared definition stays for other readers.
    conn.execute("DELETE FROM public.custom_cbl_lists WHERE id = 880200", &[])
        .await
        .expect("deleting the owner's own list must not be blocked by a shared definition");
    let definition = conn
        .query_one(
            "SELECT authority_custom_cbl_list_id FROM public.global_cbl_definitions WHERE name = 'Deletable'",
            &[],
        )
        .await
        .unwrap();
    let authority: Option<i32> = definition.get(0);
    assert_eq!(authority, None, "deleted list provenance must clear");
    let survivors: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions WHERE name = 'Deletable'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        survivors, 1,
        "shared definition must survive the local delete"
    );
}

#[tokio::test]
async fn deleting_authority_list_keeps_unresolved_source_evidence() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (881001, 'unres', 'unres@example.com', 'hash', NOW());
        INSERT INTO public.cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (881010, 'JoshCLWren/CBL-ReadingLists', 'rev-u', NOW(), NOW(), NOW());
        INSERT INTO public.cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
        VALUES (881500, 881010, 'Marvel/U.cbl', 'U Event', 1, 'hash-u', 'rev-u', TRUE, NOW(), NOW());
        -- No external issue identity: this entry is an unresolved reference that
        -- must survive even after the authority legacy list is deleted.
        INSERT INTO public.cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year, publication_year,
           external_issue_identity_id, external_series_identity_id, created_at)
        VALUES (881700, 881500, 1, 'U-Men', '9', 2020, 2020, NULL, NULL, NOW());
        INSERT INTO public.custom_cbl_lists (id, user_id, name, description, created_at, updated_at, mode)
        VALUES (881200, 881001, 'Unresolved', 'u', NOW(), NOW(), 'loose');
        INSERT INTO public.custom_cbl_source_links
          (id, user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha, source_content_hash, created_at, updated_at, list_version)
        VALUES (881300, 881001, 881500, 881200, 'rev-u', 'hash-u', NOW(), NOW(), 1);
        "#,
    )
    .await
    .unwrap();

    let migration_sql = include_str!("../../migrate/migrations/V12__global_cbl_definitions.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    let recorded: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_unresolved_references ur \
             JOIN public.global_cbl_definitions d ON d.id = ur.definition_id \
             WHERE d.name = 'Unresolved' AND ur.series_name = 'U-Men' AND ur.issue_number = '9'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(recorded, 1, "unresolved source reference must be recorded");

    conn.execute("DELETE FROM public.custom_cbl_lists WHERE id = 881200", &[])
        .await
        .expect("deleting the authority list must not be blocked");

    let row = conn
        .query_one(
            "SELECT ur.custom_cbl_list_id \
             FROM public.global_cbl_definition_unresolved_references ur \
             JOIN public.global_cbl_definitions d ON d.id = ur.definition_id \
             WHERE d.name = 'Unresolved' AND ur.series_name = 'U-Men' AND ur.issue_number = '9'",
            &[],
        )
        .await
        .expect("unresolved source evidence must survive deletion of the legacy list");
    let list_id: Option<i32> = row.get(0);
    assert_eq!(
        list_id, None,
        "deleted legacy list provenance must clear while evidence remains"
    );
    let survivors: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definitions WHERE name = 'Unresolved'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        survivors, 1,
        "shared definition must survive the local delete"
    );
}
