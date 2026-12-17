//! Mounted adoption statement budget at 500, 1,000 and 2,000 entries.

use super::{database, post_commit_to, transaction_budget, COMMIT_BUDGET_COMMANDS, SERIES_COUNT};
use axum::http::StatusCode;
use comicpile_roll_service::{db, test_support, AppState};
use serde_json::json;
use std::sync::Arc;

async fn seed_source(
    state: &Arc<AppState>,
    source_list_id: i32,
    entry_count: i32,
    series_count: i32,
    base_identity: i32,
    base_entry: i32,
) {
    let conn = db::checkout(state).await.expect("seed connection");
    let last = entry_count - 1;
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES ({source_list_id}, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109-scale', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES ({source_list_id}, {source_list_id}, 'DC/Green Lantern/Green Lantern Scale.cbl',
            'Green Lantern Scale', {entry_count}, 'h-7109-scale', 'rev-7109-scale', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT {base_identity} + n, 'comicvine', 'issue', format('7109-scale-{source_list_id}-%s', n), '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, {last}) AS n;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        SELECT {base_entry} + n, {source_list_id}, n,
               format('Scale Series %s', n % {series_count}),
               (n / {series_count})::text, 2005, 2005, {base_identity} + n, NOW()
        FROM generate_series(0, {last}) AS n;
        "#
    ))
    .await
    .expect("seed scaled CBL source");
}

/// #7109: constant round-trip budget holds at larger adoption sizes (500/1000/2000).
/// Bounds SQL command count, not transferred rows or overall database work.
#[tokio::test]
async fn adoption_commit_scales_500_1000_2000_within_constant_budget_7109() {
    for (entry_count, source_list_id, base_identity, base_entry) in [
        (500_i32, 7_109_500_i32, 80_000_000_i32, 81_000_000_i32),
        (1000_i32, 7_109_600_i32, 82_000_000_i32, 83_000_000_i32),
        (2000_i32, 7_109_700_i32, 84_000_000_i32, 86_000_000_i32),
    ] {
        let (state, _guard) = database().await;
        let (token, csrf, _user_id) =
            test_support::seeded_user::seed_user(&state, &format!("cp-7109-scale-{entry_count}"))
                .await;
        seed_source(
            &state,
            source_list_id,
            entry_count,
            SERIES_COUNT,
            base_identity,
            base_entry,
        )
        .await;
        let payload = json!({
            "entry_decisions": {},
            "series_decisions": [],
            "series_overrides": [],
            "content_hash": "h-7109-scale",
            "revision_sha": "rev-7109-scale",
            "idempotency_key": format!("7109-scale-{entry_count}")
        });
        let ((status, body), commands) = transaction_budget::check_counted(post_commit_to(
            &state,
            &token,
            &csrf,
            source_list_id,
            payload,
        ))
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{status} size={entry_count} {body}"
        );
        assert_eq!(
            body["unresolved_positions"],
            json!([]),
            "size={entry_count} {body}"
        );
        assert_eq!(
            body["excluded_positions"],
            json!([]),
            "size={entry_count} {body}"
        );
        let created = body["created_positions"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default();
        let reused = body["reused_positions"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default();
        assert_eq!(
            created + reused,
            entry_count as usize,
            "size={entry_count} {body}"
        );
        assert!(
            commands <= COMMIT_BUDGET_COMMANDS,
            "size={entry_count} sent {commands} SQL commands; expected at most {COMMIT_BUDGET_COMMANDS}"
        );

        // Verify ordered membership and no duplicate issue ids, mirroring the
        // 234-entry test (adoption_7109_bounded.rs:217-244).
        let list_id = body["custom_cbl_list_id"]
            .as_i64()
            .expect("list id") as i32;
        let conn = db::checkout(&state).await.expect("verify connection");

        // 1. One row per position, positions 0..entry_count-1
        let entry_count_row: sqlx::Row = conn
            .query_one(
                "SELECT count(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
                &[&list_id],
            )
            .await
            .expect("entry count");
        let entry_count_db: i64 = entry_count_row.get(0);
        assert_eq!(
            entry_count_db, entry_count as i64,
            "db entry count matches payload: size={entry_count}"
        );

        // 2. Verify per-position series name and issue number order
        let membership = conn
            .query(
                "SELECT position, series_name, issue_number FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position",
                &[&list_id],
            )
            .await
            .expect("ordered source membership");
        for (position, row) in membership.iter().enumerate() {
            let n = position as i32;
            let series_name: String = row.get(1);
            let issue_number: String = row.get(2);
            // Each position has exactly one entry, positions 0..entry_count-1
            let expected_series = format!("Scale Series {}", n % SERIES_COUNT);
            assert_eq!(
                series_name, expected_series,
                "position {position}: expected series_name {} for n={n}",
                expected_series
            );
            let expected_issue_number = (n / SERIES_COUNT).to_string();
            assert_eq!(
                issue_number, expected_issue_number,
                "position {position}: expected issue_number {} for n={n}",
                expected_issue_number
            );
        }

        // 3. No duplicate issue ids (external_issue_identity_id)
        let dup_row: sqlx::Row = conn
            .query_one(
                "SELECT count(*)::bigint FROM (SELECT external_issue_identity_id FROM custom_cbl_entries WHERE list_id = $1) sub",
                &[&list_id],
            )
            .await
            .expect("dup check");
        let dup_check: i64 = dup_row.get(0);
        let distinct_row: sqlx::Row = conn
            .query_one(
                "SELECT count(*)::bigint FROM (SELECT DISTINCT external_issue_identity_id FROM custom_cbl_entries WHERE list_id = $1) sub",
                &[&list_id],
            )
            .await
            .expect("distinct check");
        let distinct_check: i64 = distinct_row.get(0);
        assert_eq!(
            dup_check, distinct_check,
            "no duplicate external_issue_identity_ids at size={entry_count}: dup={dup_check} distinct={distinct_check}"
        );

        eprintln!("7109 scale: entries={entry_count} commands={commands}");
    }
}
