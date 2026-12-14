//! #6660 release-sync reconciliation: a manually queued future issue maps
//! onto the same canonical row when ComicVine lists it (see
//! `release_sync_maps_manual_future_issue_onto_same_row_without_creating`).

use super::*;
use crate::{config::Config, test_support::DB_LOCK};
use std::sync::Arc;

async fn test_state() -> Arc<AppState> {
    let url = crate::test_support::database_url().await;
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-reading-plan-sync-test".into()),
        "RUST_ROLL_POOL_SIZE" => Some("2".to_string()),
        _ => None,
    })
    .expect("reading-plan-sync test config");
    Arc::new(AppState::new(config).expect("reading-plan-sync test state"))
}

/// #6660: a manually queued issue that ComicVine lists later with a future
/// `store_date` maps onto the same canonical row during release sync —
/// no duplicate, reader date/history/CBL intact — while the intake gate
/// still creates nothing future-dated. Once the provider date passes the
/// row is reused normally, and a later provider postponement rewrites the
/// stored identity metadata the eligibility snapshot derives from.
#[tokio::test]
async fn release_sync_maps_manual_future_issue_onto_same_row_without_creating() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (666010, 'manual-future-owner');
             INSERT INTO threads
               (id, user_id, title, issues_remaining, queue_position, status,
                total_issues, next_unread_issue_id, reading_progress)
             VALUES (666011, 666010, 'Absolute Batman: Beyond Ark M',
                     0, 1, 'active', 1, NULL, 'completed');
             INSERT INTO issues
               (id, thread_id, issue_number, status, read_at, created_at, position, on_sale_date)
             VALUES (666012, 666011, '1', 'read', '2026-12-01T00:00:00Z', NOW(), 1, '2026-12-23');
             INSERT INTO continuity_plans
               (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
             VALUES (666013, 666010, 'Manual plan', 'informational',
                     '[{\"id\":\"legacy-sentinel\",\"node_type\":\"thread\",\"ref_id\":666011,\"lane_id\":\"legacy\",\"position\":0}]'::json,
                     '[]'::json, NOW(), NOW());
             INSERT INTO custom_cbl_lists
               (id, user_id, name, description, mode, created_at, updated_at)
             VALUES (666014, 666010, 'Manual list', NULL, 'strict', NOW(), NOW());
             INSERT INTO custom_cbl_entries
               (list_id, issue_id, position, created_at, is_checkpoint, gate, skipped)
             VALUES (666014, 666012, 7, NOW(), FALSE, 'hold', TRUE);
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (666015, 'comicvine', 'series', '4050-3874', '{}'::json, NOW(), NOW());
             INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, created_at, updated_at)
             VALUES (666011, 666015, 'confirmed', NOW(), NOW());
             INSERT INTO reading_plan_release_sources
               (id, plan_id, custom_cbl_list_id, thread_id, external_identity_id,
                enabled, created_at, updated_at)
             VALUES (666016, 666013, 666014, 666011, 666015, TRUE, NOW(), NOW());",
        )
        .await
        .expect("seed manual future-issue fixture");
    drop(connection);

    let roster = serde_json::json!({
        "3874": [
            {"id": "9001", "issue_number": "1", "store_date": "2026-12-16"},
            {"id": "9002", "issue_number": "2", "store_date": "2026-12-16"}
        ]
    });
    let before_release = DateTime::parse_from_rfc3339("2026-12-11T00:00:00Z")
        .expect("as-of")
        .with_timezone(&Utc);
    let report = sync_released_issues_for_user_with_rosters(
        &state,
        666010,
        before_release,
        Some(roster.clone()),
    )
    .await
    .expect("sync before provider release");
    assert_eq!(report.failed_sources, 0);
    assert_eq!(
        report.created_issues, 0,
        "future provider rows are never created"
    );
    assert_eq!(report.future_skips, 2);
    assert_eq!(report.reused_issues, 0);

    let connection = crate::db::checkout(&state)
        .await
        .expect("verify connection");
    let issue_count: i64 = connection
        .query_one("SELECT count(*) FROM issues WHERE thread_id = 666011", &[])
        .await
        .expect("issue count")
        .get(0);
    assert_eq!(issue_count, 1, "manual issue must not be duplicated");
    let mapping: Option<(i32, String, String)> = connection
        .query_opt(
            "SELECT i.id, e.external_id, e.metadata_json::jsonb ->> 'store_date' \
             FROM issues i \
             JOIN issue_external_identity_mappings m ON m.issue_id = i.id AND m.status = 'confirmed' \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE i.thread_id = 666011 AND i.issue_number = '1'",
            &[],
        )
        .await
        .expect("mapping lookup")
        .map(|row| (row.get(0), row.get(1), row.get(2)));
    assert_eq!(
        mapping,
        Some((666012, "9001".to_string(), "2026-12-16".to_string())),
        "the same canonical row gains the confirmed mapping and provider date"
    );
    let preserved_row = connection
        .query_one(
            "SELECT status, read_at::text, on_sale_date = '2026-12-23' FROM issues WHERE id = 666012",
            &[],
        )
        .await
        .expect("preserved issue row");
    assert_eq!(preserved_row.get::<_, String>(0), "read");
    assert_eq!(
        preserved_row.get::<_, Option<String>>(1).as_deref(),
        Some("2026-12-01 00:00:00+00")
    );
    assert!(
        preserved_row.get::<_, bool>(2),
        "reader correction is never overwritten by sync"
    );
    let entry_row = connection
        .query_one(
            "SELECT issue_id, position, gate, skipped FROM custom_cbl_entries \
             WHERE list_id = 666014 AND issue_id = 666012",
            &[],
        )
        .await
        .expect("preserved CBL entry");
    assert_eq!(
        (
            entry_row.get::<_, i32>(0),
            entry_row.get::<_, i32>(1),
            entry_row.get::<_, String>(2),
            entry_row.get::<_, bool>(3),
        ),
        (666012, 7, "hold".to_string(), true)
    );
    drop(connection);

    // After the provider date passes, the manual row is reused (not
    // recreated) and the still-missing #2 is created exactly once.
    let after_release = DateTime::parse_from_rfc3339("2026-12-17T00:00:00Z")
        .expect("as-of")
        .with_timezone(&Utc);
    let report =
        sync_released_issues_for_user_with_rosters(&state, 666010, after_release, Some(roster))
            .await
            .expect("sync after provider release");
    assert_eq!(report.failed_sources, 0);
    assert_eq!(report.created_issues, 1);
    assert_eq!(report.reused_issues, 1);

    // A provider postponement then rewrites the identity metadata (the
    // value eligibility derives from) without touching the issue row.
    let postponed = serde_json::json!({
        "3874": [
            {"id": "9001", "issue_number": "1", "store_date": "2026-12-20"}
        ]
    });
    let report =
        sync_released_issues_for_user_with_rosters(&state, 666010, after_release, Some(postponed))
            .await
            .expect("sync after provider postponement");
    assert_eq!(report.failed_sources, 0);
    assert_eq!(report.future_skips, 1);

    let connection = crate::db::checkout(&state).await.expect("final connection");
    let issue_count: i64 = connection
        .query_one("SELECT count(*) FROM issues WHERE thread_id = 666011", &[])
        .await
        .expect("final issue count")
        .get(0);
    assert_eq!(issue_count, 2);
    let store_date: String = connection
        .query_one(
            "SELECT e.metadata_json::jsonb ->> 'store_date' \
             FROM external_identities e \
             JOIN issue_external_identity_mappings m ON m.external_identity_id = e.id \
             WHERE m.issue_id = 666012 AND e.external_id = '9001'",
            &[],
        )
        .await
        .expect("postponed store_date")
        .get(0);
    assert_eq!(store_date, "2026-12-20");
    let reader_date: Option<String> = connection
        .query_one(
            "SELECT on_sale_date::text FROM issues WHERE id = 666012",
            &[],
        )
        .await
        .expect("reader date after postponement")
        .get(0);
    assert_eq!(reader_date.as_deref(), Some("2026-12-23"));
    drop(connection);
}
