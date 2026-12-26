//! #7578 parity for the provider `store_date` read.
//!
//! The old expression parsed `external_identities.metadata_json`. The new one
//! reads `comicvine_issues.store_date`. These fixtures compare the two over
//! every key variant, the mapping election and the snapshot's inline copy.

use std::collections::BTreeMap;

use crate::db;
use crate::test_support;

/// Literal pre-#7578 expression, kept here so the comparison stays honest.
const PRE_CHANGE_STORE_DATE_SQL: &str = r#"(SELECT COALESCE(
           NULLIF(ei.metadata_json::jsonb ->> 'store_date', ''),
           NULLIF(ei.metadata_json::jsonb -> 'raw_provider_payload' ->> 'store_date', ''))
         FROM issue_external_identity_mappings iem
         JOIN external_identities ei ON ei.id = iem.external_identity_id
         WHERE iem.issue_id = i.id AND iem.status = 'confirmed'
           AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
         ORDER BY iem.confidence DESC NULLS LAST, ei.id
         LIMIT 1)"#;

const FIXTURE: &str = r#"
INSERT INTO users (id, username, created_at) VALUES (9151, 'store-date', NOW());

INSERT INTO external_identities
    (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
VALUES
    (8051, 'comicvine', 'issue', '4000-5101', '{"store_date":"2020-01-02"}'::json, NOW(), NOW()),
    (8052, 'comicvine', 'issue', '5102',
        '{"raw_provider_payload":{"store_date":"2019-03-04"}}'::json, NOW(), NOW()),
    (8053, 'comicvine', 'issue', '5103',
        '{"store_date":"","raw_provider_payload":{"store_date":"2018-05-06"}}'::json, NOW(), NOW()),
    (8054, 'comicvine', 'issue', '5104', '{}'::json, NOW(), NOW()),
    (8055, 'comicvine', 'issue', '5105', '{"store_date":"2017-07-08"}'::json, NOW(), NOW()),
    (8056, 'comicvine', 'series', '4050-5106', '{"store_date":"2016-09-10"}'::json, NOW(), NOW()),
    (8057, 'comicvine', 'issue', '5107',
        '{"store_date":"2015-11-12","raw_provider_payload":{"store_date":"2014-01-01"}}'::json,
        NOW(), NOW()),
    (8058, 'comicvine', 'issue', 'not-a-number', '{"store_date":"2013-02-03"}'::json, NOW(), NOW());

INSERT INTO threads
    (id, user_id, title, issues_remaining, queue_position, status, created_at)
VALUES (9251, 9151, 'Store dates', 9, 1, 'active', NOW());

INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
    (9251, 9251, '1', 'unread', NOW(), 1),
    (9252, 9251, '2', 'unread', NOW(), 2),
    (9253, 9251, '3', 'unread', NOW(), 3),
    (9254, 9251, '4', 'unread', NOW(), 4),
    (9255, 9251, '5', 'unread', NOW(), 5),
    (9256, 9251, '6', 'unread', NOW(), 6),
    (9257, 9251, '7', 'unread', NOW(), 7),
    (9258, 9251, '8', 'unread', NOW(), 8),
    (9259, 9251, '9', 'unread', NOW(), 9);

INSERT INTO issue_external_identity_mappings
    (id, issue_id, external_identity_id, status, confidence, evidence_source, evidence_json,
     created_at, updated_at)
VALUES
    (9351, 9251, 8051, 'confirmed', 1.0, 'parity', '{}'::json, NOW(), NOW()),
    (9352, 9252, 8052, 'confirmed', 1.0, 'parity', '{}'::json, NOW(), NOW()),
    (9353, 9253, 8053, 'confirmed', 1.0, 'parity', '{}'::json, NOW(), NOW()),
    -- Election: the winning mapping has no date, so the lower one never counts.
    (9354, 9254, 8054, 'confirmed', 0.9, 'parity', '{}'::json, NOW(), NOW()),
    (9355, 9254, 8055, 'confirmed', 0.5, 'parity', '{}'::json, NOW(), NOW()),
    -- Series identities and candidate mappings never supply a date.
    (9356, 9255, 8056, 'confirmed', 1.0, 'parity', '{}'::json, NOW(), NOW()),
    (9357, 9256, 8055, 'candidate', 1.0, 'parity', '{}'::json, NOW(), NOW()),
    (9358, 9257, 8057, 'confirmed', 1.0, 'parity', '{}'::json, NOW(), NOW()),
    (9359, 9258, 8058, 'confirmed', 1.0, 'parity', '{}'::json, NOW(), NOW());
"#;

type Dates = BTreeMap<i32, Option<String>>;

async fn dates<C: deadpool_postgres::GenericClient>(conn: &C, expr: &str) -> Dates {
    let sql = format!("SELECT i.id, {expr} FROM issues i WHERE i.thread_id = 9251 ORDER BY i.id");
    conn.query(sql.as_str(), &[])
        .await
        .expect("store dates")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
}

#[tokio::test]
async fn typed_store_date_matches_the_json_read_for_every_key_variant() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("store date connection");
    conn.batch_execute(FIXTURE).await.expect("seed store dates");

    let mut old = dates(&conn, PRE_CHANGE_STORE_DATE_SQL).await;
    let new = dates(&conn, super::CONFIRMED_PROVIDER_STORE_DATE_SQL).await;

    // An identity whose external_id is not a ComicVine number has no typed
    // row: the import never writes one, so the JSON date it carried drops
    // out of the typed read.
    assert_eq!(old.get(&9258), Some(&Some("2013-02-03".to_string())));
    assert_eq!(new.get(&9258), Some(&None::<String>));
    old.insert(9258, None);
    assert_eq!(old, new, "typed store dates changed");

    let day = |s: &str| Some(s.to_string());
    let expected: Dates = BTreeMap::from([
        (9251, day("2020-01-02")),
        (9252, day("2019-03-04")),
        (9253, day("2018-05-06")),
        (9254, None),
        (9255, None),
        (9256, None),
        (9257, day("2015-11-12")),
        (9258, None),
        (9259, None),
    ]);
    assert_eq!(new, expected);

    // The snapshot CTE inlines the same expression. Its JSON must agree.
    let snapshot = format!(
        "WITH me AS (SELECT 9151::int AS user_id),\n{},\n{}\nSELECT value::text FROM snapshot",
        super::snapshot_ctes(),
        super::snapshot_projection()
    );
    let encoded: String = conn
        .query_one(snapshot.as_str(), &[])
        .await
        .expect("snapshot row")
        .get(0);
    let value: serde_json::Value = serde_json::from_str(&encoded).expect("decode snapshot");
    let issues = value["issues"].as_array().expect("snapshot issues");
    assert_eq!(issues.len(), expected.len(), "snapshot must retain one row per owned issue, including unmapped issues");
    // #7783: each snapshot issue is a fixed-order value array. Decode it with
    // the loader's own row type instead of reading named keys.
    let inline: Dates = issues
        .iter()
        .map(|issue| {
            let row: crate::option_inputs::IssueRow =
                serde_json::from_value(issue.clone()).expect("decode snapshot issue row");
            (row.id, row.provider_on_sale_date)
        })
        .collect();
    assert_eq!(inline, expected, "snapshot inline copy differs");
}
