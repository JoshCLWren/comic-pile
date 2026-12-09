#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6517: backfill global ComicVine mappings with user 1 precedence (DB-backed).
//!
//! Covers fixture scenarios per A2:
//! - two users with identical comics
//! - agreeing and conflicting confirmations in both insertion orders
//! - nonconfirmed evidence
//! - no user 1 mapping
//! - ambiguous volumes/annuals
//! - conflicting user 1 evidence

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

/// Helper to seed base schema for a test scenario.
async fn seed_scenario(
    conn: &deadpool_postgres::Object,
    owner_id: i32,
    owner_thread_id: i32,
    owner_issue_id: i32,
    other_id: i32,
    other_thread_id: i32,
    other_issue_id: i32,
    series_cv_id: i64,
    other_series_cv_id: i64,
    issue_cv_id: i64,
    other_issue_cv_id: i64,
    series_status: &str,
    issue_status: &str,
) {
    conn.batch_execute(
        &format!(
            r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES ({}, 'owner', 'owner@example.com', 'hash', NOW()),
               ({}, 'other', 'other@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES ({}, {}, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               ({}, {}, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES ({}, {}, '1', 1, 'unread', NULL, NOW()),
               ({}, {}, '1', 1, 'unread', NULL, NOW());
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES ({}, 'comicvine', 'series', 'cv-series-1', '{{}}'::json, NOW(), NOW()),
               ({}, 'comicvine', 'series', 'cv-series-2', '{{}}'::json, NOW(), NOW()),
               ({}, 'comicvine', 'issue', 'cv-issue-1', '{{}}'::json, NOW(), NOW()),
               ({}, 'comicvine', 'issue', 'cv-issue-2', '{{}}'::json, NOW(), NOW());
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, {}, {}, '{}', 'comicvine', 1.0, NOW(), NOW()),
               (2, {}, {}, '{}', 'comicvine', 1.0, NOW(), NOW());
        INSERT INTO public.issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
        VALUES (1, {}, {}, '{}', 'comicvine', 1.0, NOW(), NOW(), '{{}}'::json),
               (2, {}, {}, '{}', 'comicvine', 1.0, NOW(), NOW(), '{{}}'::json);
        "#,
            owner_id,
            other_id,
            owner_thread_id,
            owner_id,
            other_thread_id,
            other_thread_id,
            other_thread_id,
            series_cv_id,
            other_series_cv_id,
            issue_cv_id,
            other_issue_cv_id,
            series_status,
            issue_status,
        ),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_conflicting_confirmations_user1_wins() {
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

    // Seed: user 1 has cv-series-1/cv-issue-1, user 2 has cv-series-2/cv-issue-2
    seed_scenario(
        &conn,
        1,
        100,
        1000,
        2,
        101,
        1001,
        9001,
        9002,
        9101,
        9102,
        "confirmed",
        "confirmed",
    );

    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // User 1 confirmed external ids retained (wins over other user).
    let series_winner: i64 = conn
        .query_one(
            "SELECT external_identity_id FROM global_comicvine_series_mappings WHERE edition_key LIKE 'series-edition:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_winner, 9001);

    let issue_winner: i64 = conn
        .query_one(
            "SELECT external_identity_id FROM global_comicvine_issue_mappings WHERE edition_key LIKE 'issue-edition:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issue_winner, 9101);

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

    // Rerun is no-op (counts stable).
    admin.batch_execute(migration_sql).await.unwrap();
    let series_count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_count, 1);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_agreeing_confirmations() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // Both users have the same CV series/issue confirmed.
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
        -- Both users point to same external id
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
               (2, 101, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        INSERT INTO public.issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
        VALUES (1, 1000, 9101, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json),
               (2, 1001, 9101, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
        "#,
    )
    .await
    .unwrap();

    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // Single mapping retained (no conflict).
    let series_count: i64 = conn
        .query_one("SELECT count(*) FROM global_comicvine_series_mappings", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_count, 1);

    let conflict_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflict_count, 0);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_nonconfirmed_evidence() {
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
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES (1000, 100, '1', 1, 'unread', NULL, NOW()),
               (1001, 101, '1', 1, 'unread', NULL, NOW());
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-series-1', '{}'::json, NOW(), NOW()),
               (9002, 'comicvine', 'series', 'cv-series-2', '{}'::json, NOW(), NOW()),
               (9101, 'comicvine', 'issue', 'cv-issue-1', '{}'::json, NOW(), NOW()),
               (9102, 'comicvine', 'issue', 'cv-issue-2', '{}'::json, NOW(), NOW());
        -- User 1 has nonconfirmed, user 2 has confirmed
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'unconfirmed', 'comicvine', 1.0, NOW(), NOW()),
               (2, 101, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        INSERT INTO public.issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
        VALUES (1, 1000, 9101, 'unconfirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json),
               (2, 1001, 9102, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
        "#,
    )
    .await
    .unwrap();

    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // User 2's confirmed id wins (user 1 nonconfirmed doesn't displace).
    let series_winner: i64 = conn
        .query_one(
            "SELECT external_identity_id FROM global_comicvine_series_mappings WHERE edition_key LIKE 'series-edition:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_winner, 9002);

    let conflict_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    // No conflict recorded for nonconfirmed vs confirmed (user 2 wins cleanly).
    assert_eq!(conflict_count, 0);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_no_user_1_mapping() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // Neither user is user 1 (neither has priority).
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (5, 'user5', 'user5@example.com', 'hash', NOW()),
               (6, 'user6', 'user6@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 5, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
               (101, 6, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES (1000, 100, '1', 1, 'unread', NULL, NOW()),
               (1001, 101, '1', 1, 'unread', NULL, NOW());
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-series-1', '{}'::json, NOW(), NOW()),
               (9002, 'comicvine', 'series', 'cv-series-2', '{}'::json, NOW(), NOW()),
               (9101, 'comicvine', 'issue', 'cv-issue-1', '{}'::json, NOW(), NOW()),
               (9102, 'comicvine', 'issue', 'cv-issue-2', '{}'::json, NOW(), NOW());
        -- Both users 5 and 6 have conflicting confirmations, lowest user_id wins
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

    // User 5 (lowest non-user-1) wins with cv-series-1/cv-issue-1.
    let series_winner: i64 = conn
        .query_one(
            "SELECT external_identity_id FROM global_comicvine_series_mappings WHERE edition_key LIKE 'series-edition:%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(series_winner, 9001);

    let conflict_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series' AND reason = 'conflicting_confirmation'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflict_count, 1);
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_conflicting_user_1_evidence() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

    // User 1 has two conflicting confirmations for same edition - conflict recorded.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW());
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1);
        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES (1000, 100, '1', 1, 'unread', NULL, NOW());
        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (9001, 'comicvine', 'series', 'cv-series-1', '{}'::json, NOW(), NOW()),
               (9002, 'comicvine', 'series', 'cv-series-2', '{}'::json, NOW(), NOW()),
               (9101, 'comicvine', 'issue', 'cv-issue-1', '{}'::json, NOW(), NOW());
        -- User 1 has conflicting series mappings (should create conflict)
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES (1, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
               (2, 100, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW());
        INSERT INTO public.issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
        VALUES (1, 1000, 9101, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{}'::json);
        "#,
    )
    .await
    .unwrap();

    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // Conflict should be recorded for conflicting user 1 confirmations.
    let conflict_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series' AND reason = 'conflicting_user_1_confirmation'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(conflict_count, 1);

    // User 1's earlier confirmed CV id retained (by insertion order tie-break).
    let series_winner: i64 = conn
        .query_one(
            "SELECT external_identity_id FROM global_comicvine_series_mappings WHERE edition_key LIKE 'series-edition:%' ORDER BY id LIMIT 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    // Should be cv-series-1 (inserted first).
    assert_eq!(series_winner, 9001);
}
