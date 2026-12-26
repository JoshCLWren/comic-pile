//! Rows elected by the dedupe statement, across every evidence path.

use super::super::creators_v2_identity::DEDUPE;
use crate::{db, test_support};

/// Issue filter, then the expected `(issue, canonical issue)` rows.
type Case<'a> = (Option<Vec<i64>>, &'a [(i64, i64)]);

#[tokio::test]
async fn dedupe_elects_one_issue_per_confirmed_comicvine_identity() {
    let state = test_support::test_state(1)
        .await
        .expect("local test database");
    let _guard = test_support::reset_for_test(&state).await;
    let client = db::checkout(&state).await.expect("test connection");
    client
        .batch_execute(
            r#"
            INSERT INTO users (id, username, created_at) VALUES
                (1, 'dedupe-reader', NOW()), (2, 'other-reader', NOW());
            INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES (8101, 'comicvine', 'issue', '4000-1', '{}'::json, NOW(), NOW()),
                   (8102, 'comicvine', 'issue', '4000-2', '{}'::json, NOW(), NOW()),
                   (8201, 'comicvine', 'series', '4050-1', '{}'::json, NOW(), NOW()),
                   (8301, 'metron', 'issue', '1', '{}'::json, NOW(), NOW());
            INSERT INTO catalog_series (id, canonical_external_identity_id, created_at, updated_at)
            VALUES (1001, 8201, NOW(), NOW());
            INSERT INTO catalog_issues
                (id, canonical_external_identity_id, catalog_series_id, created_at, updated_at)
            VALUES (9001, 8101, 1001, NOW(), NOW()), (9002, 8102, 1001, NOW(), NOW());
            INSERT INTO threads
                (id, user_id, title, issues_remaining, queue_position, status, created_at)
            VALUES (11, 1, 'A', 1, 1, 'active', NOW()), (21, 2, 'B', 1, 1, 'active', NOW());
            INSERT INTO issues
                (id, thread_id, issue_number, status, created_at, position, catalog_issue_id)
            SELECT n, 11, n::text, 'unread', NOW(), n - 100,
                   CASE n WHEN 102 THEN 9001 WHEN 103 THEN 9002 WHEN 104 THEN 9002 END
            FROM generate_series(101, 109) n;
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (201, 21, '1', 'unread', NOW(), 1);
            UPDATE issues SET merged_into_issue_id = 101 WHERE id = 108;
            INSERT INTO issue_external_identity_mappings
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json,
                 created_at, updated_at)
            SELECT id, issue_id, identity_id, status, 'test', '{}'::json, NOW(), NOW()
            FROM (VALUES (1, 101, 8101, 'confirmed'), (2, 105, 8102, 'candidate'),
                         (3, 106, 8201, 'confirmed'), (4, 107, 8301, 'confirmed'),
                         (5, 108, 8101, 'confirmed'), (6, 109, 8101, 'confirmed'),
                         (7, 201, 8101, 'confirmed')) m(id, issue_id, identity_id, status);
            "#,
        )
        .await
        .expect("seed dedupe fixture");

    let cases: [Case; 2] = [
        (
            None,
            &[
                (101, 101),
                (102, 101),
                (103, 103),
                (104, 103),
                (105, 105),
                (106, 106),
                (107, 107),
                (109, 101),
            ],
        ),
        (Some(vec![102, 104, 109]), &[(102, 102), (104, 104), (109, 102)]),
    ];
    for (filter, expected) in cases {
        let mut rows: Vec<(i64, i64)> = client
            .query(DEDUPE, &[&1i32, &filter])
            .await
            .expect("dedupe rows")
            .iter()
            .map(|row| (row.get(0), row.get(1)))
            .collect();
        rows.sort_unstable();
        assert_eq!(rows, expected, "filter {filter:?}");
    }
}
