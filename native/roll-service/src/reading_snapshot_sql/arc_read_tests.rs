//! #7896: the shared full and compact snapshot readers read filter tag ids
//! from `roll_tag_filter_tags` and assignment targets from `tag_assignments_arc`.
//!
//! These fixtures write only the new storage (never the legacy array or target
//! columns), so a silent fallback to the mirrored legacy columns fails closed.

use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

use crate::{
    db,
    option_inputs::{self, compact, OptionInputs, SnapshotRows},
    test_support,
};

fn full_statement() -> String {
    format!(
        "WITH me AS (SELECT $1::int AS user_id),\n{},\n{}\nSELECT value::text FROM snapshot",
        super::snapshot_ctes(),
        super::snapshot_projection()
    )
}

fn compact_statement() -> String {
    format!(
        "WITH me AS (SELECT $1::int AS user_id),\n{}\nSELECT value::text FROM snapshot",
        compact::compact_snapshot_ctes()
    )
}

async fn snapshot_values(
    conn: &deadpool_postgres::Object,
) -> (Value, Value, OptionInputs, OptionInputs) {
    let full_raw: String = conn
        .query_one(&full_statement(), &[&9910i32])
        .await
        .expect("full snapshot")
        .get(0);
    let compact_raw: String = conn
        .query_one(&compact_statement(), &[&9910i32])
        .await
        .expect("compact snapshot")
        .get(0);
    let full: Value = serde_json::from_str(&full_raw).expect("full snapshot json");
    let compact_json: Value = serde_json::from_str(&compact_raw).expect("compact snapshot json");
    let full_inputs = option_inputs::assemble_snapshot(
        serde_json::from_str::<SnapshotRows>(&full_raw).expect("full snapshot rows"),
    )
    .expect("assemble full snapshot");
    let compact_inputs = compact::assemble_compact(
        serde_json::from_str::<compact::CompactSnapshot>(&compact_raw)
            .expect("compact snapshot rows"),
    )
    .expect("assemble compact snapshot");
    (full, compact_json, full_inputs, compact_inputs)
}

fn assert_hits(inputs: &OptionInputs, expected: &BTreeMap<i32, BTreeSet<i32>>) {
    assert_eq!(&inputs.roll_filter_issue_tag_hits, expected);
}

#[tokio::test]
async fn snapshots_read_filter_joins_and_assignment_arcs_directly() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("arc read connection");
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES (9910, 'arc-reader', NOW());
        INSERT INTO tags
            (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
        VALUES (99101, 'include', 'include', 'global', NULL, '#000000', NOW(), NOW()),
               (99102, 'both', 'both', 'global', NULL, '#000000', NOW(), NOW());
        INSERT INTO threads
            (id, user_id, title, issues_remaining, queue_position, status, created_at)
        VALUES (99111, 9910, 'Arc Series', 2, 1, 'active', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (99112, 99111, '1', 'unread', NOW(), 1),
               (99113, 99111, '2', 'unread', NOW(), 2);
        INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at, mode)
        VALUES (99114, 9910, 'Arc List', NOW(), NOW(), 'loose');
        INSERT INTO custom_cbl_entries (id, list_id, issue_id, position, created_at, gate, skipped)
        VALUES (99115, 99114, 99113, 1, NOW(), 'none', false);
        -- Legacy arrays stay empty; the trigger mirrors them into the join table.
        INSERT INTO roll_tag_filters
            (user_id, include_mode, include_tag_ids, exclude_tag_ids, updated_at)
        VALUES (9910, 'any', '{}', '{}', NOW());
        -- New-storage-only writes.
        INSERT INTO roll_tag_filter_tags (user_id, tag_id, mode)
        VALUES (9910, 99101, 'include'),
               (9910, 99102, 'include'),
               (9910, 99102, 'exclude');
        INSERT INTO tag_assignments_arc (id, tag_id, created_at, issue_id)
        VALUES (99201, 99101, NOW(), 99112);
        INSERT INTO tag_assignments_arc (id, tag_id, created_at, thread_id)
        VALUES (99202, 99101, NOW(), 99111);
        INSERT INTO tag_assignments_arc (id, tag_id, created_at, custom_cbl_list_id)
        VALUES (99203, 99102, NOW(), 99114);
        "#,
    )
    .await
    .expect("seed new-storage-only fixture");

    let (full, compact, full_inputs, compact_inputs) = snapshot_values(&conn).await;
    let expected_filter = json!(["any", [99101, 99102], [99102]]);
    assert_eq!(full["roll_tag_filter"], expected_filter);
    assert_eq!(compact["roll_tag_filter"], expected_filter);
    assert_eq!(
        full["roll_filter_issue_tag_hits"],
        json!([[99112, 99101], [99113, 99101], [99113, 99102]])
    );
    assert_eq!(
        compact["tag_hits"],
        json!([
            ["Issue", 99112, 99101],
            ["Thread", 99111, 99101],
            ["ReadingList", 99114, 99102]
        ])
    );
    let expected_hits: BTreeMap<i32, BTreeSet<i32>> = BTreeMap::from([
        (99112, BTreeSet::from([99101])),
        (99113, BTreeSet::from([99101, 99102])),
    ]);
    assert_hits(&full_inputs, &expected_hits);
    assert_hits(&compact_inputs, &expected_hits);

    // Exclusion wins when a tag occurs in both modes.
    let filter = full_inputs
        .roll_tag_filter
        .as_ref()
        .expect("decoded filter");
    assert!(crate::roll_tag_filter_query::is_active(filter));
    assert!(crate::roll_tag_filter_query::matches(
        filter,
        &expected_hits[&99112]
    ));
    assert!(!crate::roll_tag_filter_query::matches(
        filter,
        &expected_hits[&99113]
    ));

    // Change only the join and arc rows; both snapshots must follow.
    conn.batch_execute(
        "DELETE FROM roll_tag_filter_tags WHERE user_id = 9910 AND mode = 'exclude';
         DELETE FROM tag_assignments_arc WHERE id = 99203;",
    )
    .await
    .expect("change new-storage rows");
    let legacy = conn
        .query_one(
            "SELECT include_tag_ids, exclude_tag_ids FROM roll_tag_filters WHERE user_id = 9910",
            &[],
        )
        .await
        .expect("legacy filter row");
    let include: Option<Vec<i32>> = legacy.get(0);
    let exclude: Option<Vec<i32>> = legacy.get(1);
    assert!(include.as_ref().is_none_or(Vec::is_empty));
    assert!(exclude.as_ref().is_none_or(Vec::is_empty));
    let legacy_assignments: i64 = conn
        .query_one("SELECT count(*) FROM tag_assignments", &[])
        .await
        .expect("legacy assignment count")
        .get(0);
    assert_eq!(legacy_assignments, 0);

    let (full, compact, full_inputs, compact_inputs) = snapshot_values(&conn).await;
    assert_eq!(full["roll_tag_filter"], json!(["any", [99101, 99102], []]));
    assert_eq!(compact["roll_tag_filter"], json!(["any", [99101, 99102], []]));
    assert_eq!(
        full["roll_filter_issue_tag_hits"],
        json!([[99112, 99101], [99113, 99101]])
    );
    assert_eq!(
        compact["tag_hits"],
        json!([["Issue", 99112, 99101], ["Thread", 99111, 99101]])
    );
    let expected_hits: BTreeMap<i32, BTreeSet<i32>> = BTreeMap::from([
        (99112, BTreeSet::from([99101])),
        (99113, BTreeSet::from([99101])),
    ]);
    assert_hits(&full_inputs, &expected_hits);
    assert_hits(&compact_inputs, &expected_hits);
}
