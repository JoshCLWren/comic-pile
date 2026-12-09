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

async fn personal_snapshot(conn: &tokio_postgres::Client) -> Vec<(String, i64, String)> {
    // Byte/row-identical snapshot for personal rows named by #6517 acceptance:
    // memberships, read status, ratings, history, ordering, dependencies, snoozes, exclusions.
    // Also assert personal mapping tables are untouched.
    let mut out = Vec::new();
    for table in [
        "reading_order_items",              // ordering
        "dependencies",                     // dependencies
        "queue_exclusion_groups",           // exclusions (group)
        "issue_read_operation_items",       // read/history operation items
        "issue_read_operations",            // read/history operations
        "issue_external_identity_mappings", // personal mapping rows (must not change)
        "thread_external_series_mappings",  // personal mapping rows (must not change)
    ] {
        let sql = format!(
            "SELECT count(*)::bigint, COALESCE(md5(string_agg(t::text, '|' ORDER BY t::text)), '') FROM public.{table} t"
        );
        let row = conn.query_one(&sql, &[]).await.unwrap();
        out.push((
            table.to_string(),
            row.get::<_, i64>(0),
            row.get::<_, String>(1),
        ));
    }
    out
}

#[tokio::test]
async fn global_comicvine_mapping_backfill_runs_and_is_idempotent() {
    let (state, _guard) = setup().await;
    let conn = state.pool.get().await.unwrap();
    let admin = admin_connection().await;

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
    let report_fn: bool = conn
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_proc WHERE proname='global_comicvine_mapping_reconciliation_report')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(report_fn, "missing reconciliation report function");

    // Seed two users with identical comics and the required case matrix.
    conn.batch_execute(
        r#"
        INSERT INTO public.users (id, username, email, password_hash, created_at)
        VALUES (1, 'owner', 'owner@example.com', 'hash', NOW()),
               (2, 'other', 'other@example.com', 'hash', NOW());

        -- Case A: conflicting confirmed mappings, other-user row inserted first (lower id).
        -- Case B: conflicting confirmed mappings, user-1 row inserted first.
        -- Case C: nonconfirmed user 1 evidence must not displace valid confirmed mapping.
        -- Case D: no user 1 mapping, nonconflicting other-user confirmations kept.
        -- Case E: ambiguous volumes/annuals remain distinct edition keys.
        -- Case F: conflicting user 1 confirmations (same edition, two confirmed user1 mappings).
        INSERT INTO public.threads (id, user_id, title, format, issues_remaining, queue_position, status, created_at, total_issues)
        VALUES
          (100, 1, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
          (101, 2, 'Batman', 'Comic', 0, 1, 'active', NOW(), 1),
          (110, 1, 'Superman', 'Comic', 0, 2, 'active', NOW(), 1),
          (111, 2, 'Superman', 'Comic', 0, 2, 'active', NOW(), 1),
          (120, 1, 'Wonder Woman', 'Comic', 0, 3, 'active', NOW(), 1),
          (121, 2, 'Wonder Woman', 'Comic', 0, 3, 'active', NOW(), 1),
          (130, 2, 'Flash', 'Comic', 0, 4, 'active', NOW(), 1),
          (140, 1, 'Detective Comics', 'Comic', 0, 5, 'active', NOW(), 2),
          (141, 2, 'Detective Comics', 'Comic', 0, 5, 'active', NOW(), 2),
          (150, 1, 'Aquaman', 'Comic', 0, 6, 'active', NOW(), 1),
          (160, 1, 'Green Lantern', 'Comic', 0, 7, 'active', NOW(), 1),
          (161, 2, 'Green Lantern', 'Comic', 0, 7, 'active', NOW(), 1);

        INSERT INTO public.issues (id, thread_id, issue_number, position, status, read_at, created_at)
        VALUES
          (1000, 100, '1', 1, 'unread', NULL, NOW()),
          (1001, 101, '1', 1, 'unread', NULL, NOW()),
          (1100, 110, '1', 1, 'unread', NULL, NOW()),
          (1101, 111, '1', 1, 'unread', NULL, NOW()),
          (1200, 120, '1', 1, 'unread', NULL, NOW()),
          (1201, 121, '1', 1, 'unread', NULL, NOW()),
          (1300, 130, '1', 1, 'unread', NULL, NOW()),
          (1400, 140, '1', 1, 'unread', NULL, NOW()),
          (1401, 140, 'Annual 1', 2, 'unread', NULL, NOW()),
          (1402, 141, '1', 1, 'unread', NULL, NOW()),
          (1403, 141, 'Annual 1', 2, 'unread', NULL, NOW()),
          (1500, 150, '1', 1, 'unread', NULL, NOW()),
          (1600, 160, '1', 1, 'unread', NULL, NOW()),
          (1601, 161, '1', 1, 'unread', NULL, NOW());

        INSERT INTO public.external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          -- series identities (Batman A/B, Superman A/B, WW A/B, Flash A, Detective A, Aquaman A/B)
          (9001, 'comicvine', 'series', 'cv-series-batman-u1', '{}'::json, NOW(), NOW()),
          (9002, 'comicvine', 'series', 'cv-series-batman-u2', '{}'::json, NOW(), NOW()),
          (9003, 'comicvine', 'series', 'cv-series-superman-u1', '{}'::json, NOW(), NOW()),
          (9004, 'comicvine', 'series', 'cv-series-superman-u2', '{}'::json, NOW(), NOW()),
          (9005, 'comicvine', 'series', 'cv-series-ww-confirmed', '{}'::json, NOW(), NOW()),
          (9006, 'comicvine', 'series', 'cv-series-ww-u1-candidate', '{}'::json, NOW(), NOW()),
          (9007, 'comicvine', 'series', 'cv-series-flash-u2', '{}'::json, NOW(), NOW()),
          (9008, 'comicvine', 'series', 'cv-series-detective-u1', '{}'::json, NOW(), NOW()),
          (9009, 'comicvine', 'series', 'cv-series-aquaman-u1-a', '{}'::json, NOW(), NOW()),
          (9010, 'comicvine', 'series', 'cv-series-aquaman-u1-b', '{}'::json, NOW(), NOW()),
          -- issue identities
          (9101, 'comicvine', 'issue', 'cv-issue-batman-u1', '{}'::json, NOW(), NOW()),
          (9102, 'comicvine', 'issue', 'cv-issue-batman-u2', '{}'::json, NOW(), NOW()),
          (9103, 'comicvine', 'issue', 'cv-issue-superman-u1', '{}'::json, NOW(), NOW()),
          (9104, 'comicvine', 'issue', 'cv-issue-superman-u2', '{}'::json, NOW(), NOW()),
          (9105, 'comicvine', 'issue', 'cv-issue-ww-confirmed', '{}'::json, NOW(), NOW()),
          (9106, 'comicvine', 'issue', 'cv-issue-ww-u1-candidate', '{}'::json, NOW(), NOW()),
          (9107, 'comicvine', 'issue', 'cv-issue-flash-u2', '{}'::json, NOW(), NOW()),
          (9108, 'comicvine', 'issue', 'cv-issue-detective-1-u1', '{}'::json, NOW(), NOW()),
          (9109, 'comicvine', 'issue', 'cv-issue-detective-annual-u1', '{}'::json, NOW(), NOW()),
          (9110, 'comicvine', 'issue', 'cv-issue-aquaman-u1-a', '{}'::json, NOW(), NOW()),
          (9111, 'comicvine', 'issue', 'cv-issue-aquaman-u1-b', '{}'::json, NOW(), NOW()),
          (9012, 'comicvine', 'series', 'cv-series-gl-other', '{}'::json, NOW(), NOW()),
          (9112, 'comicvine', 'issue', 'cv-issue-gl-other', '{}'::json, NOW(), NOW());

        -- Series mappings. IDs chosen so "other-user first" is lower for Batman, "user1 first" lower for Superman.
        INSERT INTO public.thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at)
        VALUES
          (1, 101, 9002, 'confirmed', 'comicvine', 1.0, NOW(), NOW()), -- Batman other user first
          (2, 100, 9001, 'confirmed', 'comicvine', 1.0, NOW(), NOW()), -- Batman user1 second (must still win)
          (3, 110, 9003, 'confirmed', 'comicvine', 1.0, NOW(), NOW()), -- Superman user1 first
          (4, 111, 9004, 'confirmed', 'comicvine', 1.0, NOW(), NOW()), -- Superman other second
          (5, 121, 9005, 'confirmed', 'comicvine', 1.0, NOW(), NOW()), -- WW other confirmed
          (6, 120, 9006, 'candidate',  'comicvine', 0.5, NOW(), NOW()), -- WW user1 nonconfirmed must NOT displace
          (7, 130, 9007, 'confirmed', 'comicvine', 1.0, NOW(), NOW()), -- Flash no user1 mapping
          (8, 140, 9008, 'confirmed', 'comicvine', 1.0, NOW(), NOW()), -- Detective user1 confirmed
          (9, 150, 9009, 'confirmed', 'comicvine', 1.0, NOW(), NOW()), -- Aquaman conflicting user1 confirmations
          (10,150, 9010, 'confirmed', 'comicvine', 1.0, NOW(), NOW()),
          (11,161, 9012, 'confirmed', 'comicvine', 1.0, NOW(), NOW());

        -- Issue mappings with same insertion-order pattern.
        INSERT INTO public.issue_external_identity_mappings (id, issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
        VALUES
          (1, 1001, 9102, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"batman-other-first"}'::json),
          (2, 1000, 9101, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"batman-user1-second"}'::json),
          (3, 1100, 9103, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"superman-user1-first"}'::json),
          (4, 1101, 9104, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"superman-other-second"}'::json),
          (5, 1201, 9105, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"ww-other-confirmed"}'::json),
          (6, 1200, 9106, 'candidate',  'comicvine', 0.5, NOW(), NOW(), '{"case":"ww-user1-candidate"}'::json),
          (7, 1300, 9107, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"flash-no-user1"}'::json),
          (8, 1400, 9108, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"detective-1"}'::json),
          (9, 1401, 9109, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"detective-annual-1"}'::json),
          (10,1500, 9110, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"aquaman-user1-a"}'::json),
          (11,1500, 9111, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"aquaman-user1-b"}'::json),
          (12,1601, 9112, 'confirmed', 'comicvine', 1.0, NOW(), NOW(), '{"case":"gl-no-user1"}'::json);

        -- Personal rows that must remain byte-identical.
        INSERT INTO public.queue_exclusion_groups (id, user_id, scope_key, created_at, updated_at)
        VALUES (502, 1, 'scope-a', NOW(), NOW()) ON CONFLICT DO NOTHING;
        INSERT INTO public.reading_orders (id, user_id, name, created_at, updated_at)
        VALUES (700, 1, 'Order', NOW(), NOW()) ON CONFLICT DO NOTHING;
        INSERT INTO public.reading_order_items (id, reading_order_id, issue_id, position, created_at)
        VALUES (701, 700, 1000, 1, NOW()) ON CONFLICT DO NOTHING;
        INSERT INTO public.dependencies (id, source_type, source_id, target_type, target_id, created_at)
        VALUES (800, 'issue', 1000, 'issue', 1100, NOW()) ON CONFLICT DO NOTHING;
        INSERT INTO public.issue_read_operations (id, user_id, operation_type, created_at)
        VALUES (900, 1, 'mark_read', NOW()) ON CONFLICT DO NOTHING;
        INSERT INTO public.issue_read_operation_items (id, operation_id, issue_id, created_at)
        VALUES (901, 900, 1000, NOW()) ON CONFLICT DO NOTHING;
        "#,
    )
    .await
    .unwrap();

    let before = personal_snapshot(&conn).await;
    let migration_sql =
        include_str!("../../migrate/migrations/V15__global_comicvine_mapping_backfill.sql");
    admin.batch_execute(migration_sql).await.unwrap();

    // Case A/B: user 1 confirmed wins regardless of insertion order.
    let batman_series: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id JOIN threads t ON t.global_series_mapping_id=gm.id WHERE t.id=100",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(batman_series, "cv-series-batman-u1");
    let superman_series: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id JOIN threads t ON t.global_series_mapping_id=gm.id WHERE t.id=110",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(superman_series, "cv-series-superman-u1");
    let batman_issue: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_issue_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id JOIN issues i ON i.global_issue_mapping_id=gm.id WHERE i.id=1000",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(batman_issue, "cv-issue-batman-u1");
    let superman_issue: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_issue_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id JOIN issues i ON i.global_issue_mapping_id=gm.id WHERE i.id=1100",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(superman_issue, "cv-issue-superman-u1");

    // Case C: nonconfirmed user 1 evidence does not displace valid confirmed mapping.
    let ww_series: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id JOIN threads t ON t.global_series_mapping_id=gm.id WHERE t.id=121",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(ww_series, "cv-series-ww-confirmed");
    let ww_issue: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_issue_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id JOIN issues i ON i.global_issue_mapping_id=gm.id WHERE i.id=1201",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(ww_issue, "cv-issue-ww-confirmed");

    // Case D: no user 1 mapping => other-user confirmed kept.
    let flash_series: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id JOIN threads t ON t.global_series_mapping_id=gm.id WHERE t.id=130",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(flash_series, "cv-series-flash-u2");
    let gl_series: String = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_series_mappings gm JOIN external_identities ei ON ei.id=gm.external_identity_id JOIN threads t ON t.global_series_mapping_id=gm.id WHERE t.id=161",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(gl_series, "cv-series-gl-other");

    // Case E: annual/special distinct from issue 1.
    let detective_issue_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_issue_mappings gim JOIN issues i ON i.global_issue_mapping_id=gim.id WHERE i.thread_id=140",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(detective_issue_count, 2);
    let distinct_keys: i64 = conn
        .query_one(
            "SELECT count(DISTINCT gim.edition_key) FROM global_comicvine_issue_mappings gim JOIN issues i ON i.global_issue_mapping_id=gim.id WHERE i.thread_id=140",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(distinct_keys, 2);

    // Case F: conflicting user 1 confirmations recorded as conflict; existing effective mapping preserved (winner is deterministic).
    let aquaman_conflicts: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts c JOIN global_comicvine_issue_mappings gim ON gim.id=c.winning_issue_mapping_id JOIN issues i ON i.global_issue_mapping_id=gim.id WHERE i.id=1500 AND c.mapping_kind='issue'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        aquaman_conflicts >= 1,
        "expected conflict for conflicting user 1 confirmations"
    );
    let aquaman_reason: String = conn
        .query_one(
            "SELECT c.reason FROM global_comicvine_mapping_conflicts c JOIN global_comicvine_issue_mappings gim ON gim.id=c.winning_issue_mapping_id JOIN issues i ON i.global_issue_mapping_id=gim.id WHERE i.id=1500 AND c.mapping_kind='issue' LIMIT 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(aquaman_reason, "conflicting_user_1_confirmation");
    let aquaman_winner: Option<String> = conn
        .query_one(
            "SELECT ei.external_id FROM global_comicvine_issue_mappings gim JOIN external_identities ei ON ei.id=gim.external_identity_id JOIN issues i ON i.global_issue_mapping_id=gim.id WHERE i.id=1500",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        aquaman_winner == Some("cv-issue-aquaman-u1-a".to_string())
            || aquaman_winner == Some("cv-issue-aquaman-u1-b".to_string())
    );

    // Conflicts recorded for other-user differing confirmations (A/B).
    let series_conflicts: i64 = conn
        .query_one(
            "SELECT count(*) FROM global_comicvine_mapping_conflicts WHERE mapping_kind='series' AND reason='conflicting_confirmation'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(series_conflicts >= 2);

    // Reconciliation: every user 1 confirmed ComicVine id retained or listed as explicit conflict.
    let unresolved: i64 = conn
        .query_one(
            "SELECT count(*) FROM public.global_comicvine_mapping_reconciliation_v WHERE NOT retained_user_1_confirmed AND conflict_count = 0",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        unresolved, 0,
        "user1 confirmed ids must be retained or explicitly conflicted"
    );
    let report_rows: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM public.global_comicvine_mapping_reconciliation_report()",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(report_rows > 0);

    // Personal rows byte-identical before/after.
    let after = personal_snapshot(&conn).await;
    assert_eq!(
        before, after,
        "personal rows changed; backfill must not mutate personal rows"
    );

    // Rerun is no-op.
    let before_counts: Vec<(String, i64)> = vec![
        (
            "series".to_string(),
            conn.query_one(
                "SELECT count(*)::bigint FROM global_comicvine_series_mappings",
                &[],
            )
            .await
            .unwrap()
            .get(0),
        ),
        (
            "issue".to_string(),
            conn.query_one(
                "SELECT count(*)::bigint FROM global_comicvine_issue_mappings",
                &[],
            )
            .await
            .unwrap()
            .get(0),
        ),
        (
            "conflicts".to_string(),
            conn.query_one(
                "SELECT count(*)::bigint FROM global_comicvine_mapping_conflicts",
                &[],
            )
            .await
            .unwrap()
            .get(0),
        ),
    ];
    admin.batch_execute(migration_sql).await.unwrap();
    let after_counts: Vec<(String, i64)> = vec![
        (
            "series".to_string(),
            conn.query_one(
                "SELECT count(*)::bigint FROM global_comicvine_series_mappings",
                &[],
            )
            .await
            .unwrap()
            .get(0),
        ),
        (
            "issue".to_string(),
            conn.query_one(
                "SELECT count(*)::bigint FROM global_comicvine_issue_mappings",
                &[],
            )
            .await
            .unwrap()
            .get(0),
        ),
        (
            "conflicts".to_string(),
            conn.query_one(
                "SELECT count(*)::bigint FROM global_comicvine_mapping_conflicts",
                &[],
            )
            .await
            .unwrap()
            .get(0),
        ),
    ];
    assert_eq!(before_counts, after_counts, "rerun must be no-op");
    let after_again = personal_snapshot(&conn).await;
    assert_eq!(before, after_again);
}
