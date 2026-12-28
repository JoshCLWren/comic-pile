//! #7783 decoding of snapshot tag hits from the real SQL output.

use std::collections::BTreeSet;

use super::tests::snapshot_json;
use crate::db;
use crate::option_inputs::{self, SnapshotRows};
use crate::test_support;

/// #7783 ships every snapshot row as a fixed-order value array. A tag hit is
/// one of those rows, and it has its own decoder, so decode the real SQL
/// output end to end instead of trusting the projection text alone.
#[tokio::test]
async fn snapshot_tag_hits_decode_from_the_fixed_order_wire_array() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("tag hit connection");
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES (9901, 'tag-hit', NOW());
        INSERT INTO threads
            (id, user_id, title, issues_remaining, queue_position, status, created_at)
        VALUES (9902, 9901, 'Tagged', 1, 1, 'active', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (9903, 9902, '1', 'unread', NOW(), 1);
        INSERT INTO tags
            (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
        VALUES (9904, 'tag', 'tag', 'global', NULL, '#000000', NOW(), NOW());
        INSERT INTO tag_assignments_arc (id, tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
        VALUES (9905, 9904, NOW(), 9903, NULL, NULL);
        INSERT INTO roll_tag_filters (user_id, include_mode, updated_at)
        VALUES (9901, 'any', NOW());
        INSERT INTO roll_tag_filter_tags (user_id, tag_id, mode)
        VALUES (9901, 9904, 'include');
        "#,
    )
    .await
    .expect("seed tag hit fixture");

    let encoded = snapshot_json(&conn, 9901).await;
    let snapshot: SnapshotRows =
        serde_json::from_str(&encoded).expect("decode snapshot with tag hits");
    let inputs = option_inputs::assemble_snapshot(snapshot).expect("assemble snapshot");

    assert_eq!(inputs.roll_tag_filter.as_ref().map(|row| row.include_mode.as_str()), Some("any"));
    assert_eq!(
        inputs.roll_filter_issue_tag_hits.get(&9903),
        Some(&BTreeSet::from([9904]))
    );
}
