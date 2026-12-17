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
        let (token, csrf, user_id) =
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
        eprintln!("7109 scale: entries={entry_count} commands={commands}");

        // Check committed membership outside the measured statement window.
        let list_id = body["custom_cbl_list_id"]
            .as_i64()
            .and_then(|value| i32::try_from(value).ok())
            .expect("personal list ID");
        let conn = db::checkout(&state).await.expect("verify connection");
        let membership = conn
            .query(
                "SELECT c.position, i.id, i.issue_number, t.title, t.user_id
                 FROM custom_cbl_entries c
                 JOIN custom_cbl_lists l ON l.id = c.list_id
                 JOIN issues i ON i.id = c.issue_id
                 JOIN threads t ON t.id = i.thread_id
                 WHERE c.list_id = $1 AND l.user_id = $2
                 ORDER BY c.position",
                &[&list_id, &user_id],
            )
            .await
            .expect("ordered, owner-scoped source membership");
        assert_eq!(membership.len(), entry_count as usize, "size={entry_count}");
        let mut seen = std::collections::HashSet::with_capacity(membership.len());
        for (index, row) in membership.iter().enumerate() {
            let n = i32::try_from(index).expect("fixture position");
            let position: i32 = row.get(0);
            let issue_id: i32 = row.get(1);
            let number: String = row.get(2);
            let title: String = row.get(3);
            let owner: i32 = row.get(4);
            assert_eq!(owner, user_id, "size={entry_count} source position {n}");
            let expected_title = format!("Scale Series {}", n % SERIES_COUNT);
            assert_eq!(position, n, "size={entry_count} source position {n}");
            assert!(
                seen.insert(issue_id),
                "size={entry_count} duplicate issue {issue_id} at position {n}"
            );
            assert_eq!(
                number,
                (n / SERIES_COUNT).to_string(),
                "size={entry_count} source position {n}"
            );
            assert!(
                title == expected_title || title == format!("{expected_title} (2005)"),
                "size={entry_count} source position {n}: unexpected series title {title}"
            );
        }
    }
}
