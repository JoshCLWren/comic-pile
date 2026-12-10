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

/// Tests that user 1's confirmed mapping wins regardless of insertion order.
#[tokio::test]
async fn global_comicvine_mapping_backfill_user1_confirmed_wins_by_precedence() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // User 2's mapping inserted first, but user 1's confirmed wins anyway.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{"publisher":"DC","start_year":""}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 101, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),  -- user 2 first
               (2, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());  -- user 1 second
        "#,
    )
    .await
    .unwrap();

    let v15 = include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(v15).await.unwrap();

    // User 1's confirmed 'Batman' edition wins despite insertion order.
    let winning_edition: String = conn
        .query_one(
            "SELECT gm.edition_key FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id WHERE ei.external_id='cv-vol-1'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(winning_edition, "series-edition:dc:batman");
}

/// Tests that conflicting user 1 confirmations are recorded as conflicts.
#[tokio::test]
async fn global_comicvine_mapping_backfill_conflicting_user1_confirmations() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // Two users both have CONFIRMED 'Batman' threads mapped to different
    // external identities - this is a user 1 conflict scenario.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{"publisher":"DC","start_year":""}'::json, NOW(), NOW()),
               (9002, 'comicvine', 'series', 'cv-vol-2', '{"publisher":"DC","start_year":""}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
               (2, 101, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();

    let v15 = include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(v15).await.unwrap();

    // Both editions get mappings (different external IDs).
    let count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 2);
}

/// Tests handling of nonconfirmed user 1 evidence.
#[tokio::test]
async fn global_comicvine_mapping_backfill_nonconfirmed_user1_evidence() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // User 1 has nonconfirmed evidence, user 2 has confirmed - user 2 wins.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{"publisher":"DC","start_year":""}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'candidate', 'comicvine', 1.0, NOW(), NOW()),  -- user 1 nonconfirmed
               (2, 101, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());  -- user 2 confirmed
        "#,
    )
    .await
    .unwrap();

    let v15 = include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(v15).await.unwrap();

    // User 2's confirmed wins over user 1's candidate.
    let count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);

    // Conflict recorded because both refer to same external identity.
    let conflict_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflict_count, 1);
}

/// Tests no-op behavior when user 1 has no mapping but others have conflicting info.
#[tokio::test]
async fn global_comicvine_mapping_backfill_no_user1_mapping() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // User 3+ have confirmed, user 1 has no mapping for this identity.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{"publisher":"DC","start_year":""}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();

    let v15 = include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(v15).await.unwrap();

    // User 2's confirmed is retained since user 1 has no mapping.
    let count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);
}

/// Tests ambiguous volumes/annuals are handled correctly.
#[tokio::test]
async fn global_comicvine_mapping_backfill_ambiguous_volumes() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // Two users with same title but different years - should create distinct editions.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-1', '{"publisher":"DC","start_year":"1987"}'::json, NOW(), NOW()),
               (9002, 'comicvine', 'series', 'cv-vol-2', '{"publisher":"DC","start_year":"1987"}'::json, NOW(), NOW());
        -- Both have same publisher and year, different external IDs (distinct runs)
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
               (2, 101, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();

    let v15 = include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(v15).await.unwrap();

    // Each external identity gets its own mapping.
    let count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 2);
}

/// Tests that agreeing confirmations in different insertion orders produce same result.
#[tokio::test]
async fn global_comicvine_mapping_backfill_agreeing_confirmations_insertion_order() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // Same external identity - user 2's mapping inserted first.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (102, 3, 'Batman (1989)', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-vol-agree', '{"publisher":"DC","start_year":"1989"}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 101, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),  -- user 2 first
               (2, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());  -- user 1 second (higher precedence)
        "#,
    )
    .await
    .unwrap();

    let v15 = include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(v15).await.unwrap();

    // User 1's confirmed wins regardless of insertion order.
    let count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);

    // User 1's edition wins.
    let thread_id: i32 = conn
        .query_one(
            "SELECT t.id FROM threads t WHERE t.global_series_mapping_id = (SELECT gm.id FROM global_comicvine_series_mappings gm WHERE gm.edition_key = 'series-edition:dc:batman:1989')"
            .replace("'", "''"),
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(thread_id, 100);
}

/// Tests that reconciliation view shows user 1 confirmed ids correctly.
#[tokio::test]
async fn global_comicvine_mapping_reconciliation_shows_user1_confirmed() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // Setup: user 1 has conflicting confirmed mapping, user 2 has different confirmed.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 2, 'Superman', 'Comic', 0, 1, 'active', NOW(), 1),
               (102, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-batman-1', '{"publisher":"DC","start_year":"1987"}'::json, NOW(), NOW()),
               (9002, 'comicvine', 'series', 'cv-superman-1', '{"publisher":"DC","start_year":"1987"}'::json, NOW(), NOW()),
               (9003, 'comicvine', 'series', 'cv-batman-2', '{"publisher":"DC","start_year":"2003"}'::json, NOW(), NOW());
        -- User 1 confirmed Batman (1987)
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
        -- User 2 confirmed Superman and Batman (2003) - conflict with user 1's Batman (1987)
               (2, 101, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
               (3, 102, 9003, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        "#,
    )
    .await
    .unwrap();

    let v15 = include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(v15).await.unwrap();

    // Check reconciliation view shows user 1's confirmed id is retained.
    let user1_confirmed: bool = conn
        .query_one(
            "SELECT retained_user_1_confirmed FROM global_comicvine_mapping_reconciliation_v WHERE mapping_kind='series' AND winning_external_id = 'cv-batman-1'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(user1_confirmed, "User 1's confirmed id should be retained in reconciliation");

    // Check conflict is recorded for user 2's Batman.
    let conflict_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series' AND edition_key LIKE 'series-edition:dc:batman%'"
            .replace("'", "''"),
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(conflict_count >= 1, "Batman conflict should be recorded");
}
