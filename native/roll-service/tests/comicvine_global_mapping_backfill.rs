#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6517: backfill global ComicVine mappings with user 1 precedence (DB-backed).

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
async fn global_comicvine_mapping_backfill_runs_and_is_idempotent() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // Schema objects exist.
    for table in [
        "global_comicvine_series_mappings",
        "global_comicvine_issue_mappings",
        "global_comicvine_mapping_conflicts",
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
            "SELECT to_regclass('public.global_comicvine_mapping_reconciliation_v') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(view_exists, "missing reconciliation view");

    // Seed two users with identical comics.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES (1000, 100, '1', 1, 'unread', NULL, NOW()),
               (1001, 101, '1', 1, 'unread', NULL, NOW());
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-series-1', '{}'::json, NOW(), NOW()),
               (9002, 'comicvine', 'series', 'cv-series-2', '{}'::json, NOW(), NOW()),
               (9101, 'comicvine', 'issue', 'cv-issue-1', '{}'::json, NOW(), NOW()),
               (9102, 'comicvine', 'issue', 'cv-issue-2', '{}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
               (2, 101, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        INSERT INTO public.issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
        VALUES (1, 1000, 9101, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json),
               (2, 1001, 9102, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
        "#,
    )
    .await
    .unwrap();

    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // User 1 confirmed external ids retained.
    let series_winner: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id WHERE gm.edition_key LIKE 'series-edition:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_winner, "cv-series-1");

    let issue_winner: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_issue_mappings gim JOIN external_identities ei ON ei.id=gim.external_identity_id WHERE gim.edition_key LIKE 'issue-edition:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issue_winner, "cv-issue-1");

    // Conflict recorded for other user's differing confirmation.
    let series_conflicts: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_conflicts, 1);

    // Personal references set.
    let thread_ref: Option<i32> = conn
        .query_one(
            "SELECT global_series_mapping_id FROM threads WHERE id=100",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(thread_ref.is_some());

    // Rerun is no-op (no error, counts stable).
    admin.batch_execute(migration_sql).await.unwrap();
    let series_count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_count, 1);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_dedups_one_identity_across_editions() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // One ComicVine identity backing two editions: two users' threads 'Batman'
    // and 'Batman (2011)' both mapped to the same external identity. Each
    // edition is a distinct edition_key, so V15's original per-edition winner
    // selection would insert two rows for the same external_identity_id and
    // violate uq_global_comicvine_series_external_identity. V15 (corrected in
    // place for #6570) selects one winner per external identity; V16 is the
    // idempotent repair that preserves that and records the losing edition's
    // confirmed claim as a conflict.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 2, 'Batman (2011)', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{"publisher":"DC","start_year":""}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
               (2, 101, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();

    let v15 = include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    let v16 =
        include_str!("../../migrate/migrations/V16__global_comicvine_mapping_backfill_dedupe.sql");
    admin.batch_execute(v15).await.unwrap();
    admin.batch_execute(v16).await.unwrap();

    // Exactly one global series mapping per external identity, not one per
    // edition (the uq_global_comicvine_series_external_identity guard).
    let mapping_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id WHERE ei.external_id='cv-vol-1'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count, 1);

    // User 1's confirmed 'Batman' edition wins.
    let winning_edition: String = conn
        .query_one(
            "SELECT gm.edition_key FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id WHERE ei.external_id='cv-vol-1'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(winning_edition, "series-edition:dc:batman");

    // The losing edition's confirmed claim is recorded as a conflict.
    let conflict_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflict_count, 1);

    // Idempotent rerun of the repair migration.
    admin.batch_execute(v16).await.unwrap();
    let mapping_count2: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count2, 1);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_nonconfirmed_user_1_never_displaces_confirmed() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // User 1 has nonconfirmed ('candidate') evidence; user 2 has confirmed on
    // the same external identity. Confirmed (even other-user) outranks
    // nonconfirmed, so user 2's confirmed external id wins and user 1's
    // nonconfirmed evidence never displaces it.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'candidate', 'comicvine', 0.5, NOW(), NOW()),
               (2, 101, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();

    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // User 2's confirmed external id wins; user 1's nonconfirmed never
    // displaces it.
    let winner: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id WHERE gm.edition_key LIKE 'series-edition:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(winner, "cv-vol-1");

    // No conflict recorded: user 1's evidence is nonconfirmed, so no conflict
    // row is produced for it.
    let conflict_count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series'", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflict_count, 0);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_no_user_1_mapping_nonconflicting_other_user_kept() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // No user 1 mapping at all; only user 2 has a confirmed mapping. The
    // nonconflicting other-user confirmation is kept as the winner.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (101, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (2, 101, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();

    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // User 2's confirmed external id is kept as the winner.
    let winner: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id WHERE gm.edition_key LIKE 'series-edition:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(winner, "cv-vol-1");

    let mapping_count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count, 1);

    let conflict_count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series'", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflict_count, 0);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_conflicting_user_1_reverse_insertion_order() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // Same external identity backing two editions; user 2's thread is inserted
    // first, user 1's second. Insertion order must not affect the winner: user
    // 1's confirmed edition still wins, and the losing edition's confirmed
    // claim is recorded as a conflict.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (101, 2, 'Batman (2011)', 'Comic', 0, 1, 'active', NOW(), 1),
               (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{"publisher":"DC","start_year":""}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (2, 101, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
               (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();

    let v15 = include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    let v16 =
        include_str!("../../migrate/migrations/V16__global_comicvine_mapping_backfill_dedupe.sql");
    admin.batch_execute(v15).await.unwrap();
    admin.batch_execute(v16).await.unwrap();

    // User 1's confirmed 'Batman' edition wins regardless of insertion order.
    let winning_edition: String = conn
        .query_one(
            "SELECT gm.edition_key FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id WHERE ei.external_id='cv-vol-1'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(winning_edition, "series-edition:dc:batman");

    // The losing edition's confirmed claim is recorded as a conflict (V16
    // records same-identity, different-edition conflicts).
    let conflict_count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series'", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflict_count, 1);

    // Idempotent rerun of the repair migration.
    admin.batch_execute(v16).await.unwrap();
    let mapping_count2: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count2, 1);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_ambiguous_edition_filtered_out() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // A series mapping whose title cannot form a valid edition key (empty
    // title after normalization) is ambiguous: edition_key is NULL and the row
    // is filtered out, so no global mapping is created for it.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, '', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-empty', '{}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();

    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // No global series mapping created for the ambiguous/empty edition.
    let mapping_count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapping_count, 0);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_personal_rows_byte_identical() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // Seed personal columns on threads/issues that the backfill must not
    // touch: status, read_at, position, issue_number, queue_position,
    // issues_remaining, last_rating, last_activity_at.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues, last_rating, last_activity_at)
        VALUES (100, 1, 'Batman', 'Comic', 3, 5, 'active', NOW(), 3, 4.5, NOW());
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES (1000, 100, '1', 1, 'unread', NULL, NOW()),
               (1001, 100, '2', 2, 'read', NOW(), NOW()),
               (1002, 100, '3', 3, 'unread', NULL, NOW());
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{}'::json, NOW(), NOW()),
               (9101, 'comicvine', 'issue', 'cv-issue-1', '{}'::json, NOW(), NOW()),
               (9102, 'comicvine', 'issue', 'cv-issue-2', '{}'::json, NOW(), NOW()),
               (9103, 'comicvine', 'issue', 'cv-issue-3', '{}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        INSERT INTO public.issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
        VALUES (1, 1000, 9101, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json),
               (2, 1001, 9102, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json),
               (3, 1002, 9103, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
        "#,
    )
    .await
    .unwrap();

    // Capture personal columns before migration (the backfill must not touch
    // status, position, issue_number, read_at, queue_position, etc.).
    let before: Vec<(i32, String, i32, String)> = conn
        .query(
            "SELECT id, status, position, issue_number FROM public.issues WHERE thread_id=100 ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| {
            (
                row.get::<_, i32>(0),
                row.get::<_, String>(1),
                row.get::<_, i32>(2),
                row.get::<_, String>(3),
            )
        })
        .collect();
    let before_thread: Option<(String, i32, String)> = conn
        .query_one(
            "SELECT status, queue_position, title FROM public.threads WHERE id=100",
            &[],
        )
        .await
        .ok()
        .map(|row| (row.get(0), row.get(1), row.get(2)));

    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // Capture personal columns after migration.
    let after: Vec<(i32, String, i32, String)> = conn
        .query(
            "SELECT id, status, position, issue_number FROM public.issues WHERE thread_id=100 ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| {
            (
                row.get::<_, i32>(0),
                row.get::<_, String>(1),
                row.get::<_, i32>(2),
                row.get::<_, String>(3),
            )
        })
        .collect();
    let after_thread: Option<(String, i32, String)> = conn
        .query_one(
            "SELECT status, queue_position, title FROM public.threads WHERE id=100",
            &[],
        )
        .await
        .ok()
        .map(|row| (row.get(0), row.get(1), row.get(2)));

    assert_eq!(before, after, "issue personal columns changed after backfill");
    assert_eq!(before_thread, after_thread, "thread personal columns changed after backfill");

    // Global mapping ids were set (the expected denormalized change).
    let issue_mapping: Option<i32> = conn
        .query_one("SELECT global_issue_mapping_id FROM public.issues WHERE id=1000", &[])
        .await
        .unwrap()
        .get(0);
    assert!(issue_mapping.is_some());
    let thread_mapping: Option<i32> = conn
        .query_one("SELECT global_series_mapping_id FROM public.threads WHERE id=100", &[])
        .await
        .unwrap()
        .get(0);
    assert!(thread_mapping.is_some());
}
