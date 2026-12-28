use crate::{
    test_support::{reset_for_test, test_state},
    db::checkout,
    issue_service,
    issue_service::is_issue_merged_and_valid,
};
use std::sync::Arc;

/// Integration test verifying the full closure workflow for issue #7919.
#[tokio::test]
async fn test_issue_7919_closure_workflow() {
    // 1. Set up a clean test state and reset the database
    let state = test_state(1).await.unwrap();
    let _guard = reset_for_test(&state).await;

    // 2. Verify the issue exists and is not merged initially
    let connection = checkout(&state).await.unwrap();
    let issue_id = 479199; // Issue ID from the fixture
    let merged = is_issue_merged_and_valid(&tx, issue_id).await.unwrap();
    assert_eq!(merged, false);

    // 3. Simulate PR merge by setting merged_into_issue_id to a valid, non‑merged issue.
    //    For simplicity we reuse an existing issue that is known to be unmerged.
    //    In a real scenario this would be performed by the PR merge process.
    let target_issue_id = 479200; // Assume this issue exists and is unmerged
    // Insert the merge relationship in the same transaction
    let connection = checkout(&state).await.unwrap();
    let mut tx = connection.begin().await.unwrap();

    // Ensure the target issue exists and is not merged
    connection
        .execute(
            "INSERT INTO issues (id, thread_id, status, created_at, position, merged_into_issue_id) VALUES (1001, 1, 'unread', NOW(), 1, NULL)",
            &[]
        )
        .await.unwrap();

    // Set the merge relationship for issue 479199
    connection
        .execute(
            "UPDATE issues SET merged_into_issue_id = 1001 WHERE id = 479199",
            &[]
        )
        .await.unwrap();

    // 3. Verify the merge validation now returns true
    let merged = is_issue_merged_and_valid(&tx, issue_id).await.unwrap();
    assert_eq!(merged, true);

    // 4. Simulate test pass (no-op in this context) and acceptance criteria check.
    //    In practice this would involve running integration tests that verify
    //    business logic and user‑visible criteria.

    // 5. Verify a durable comment is generated when closing.
    //    The comment generation logic lives in `create_closure_comment`.
    //    For this integration test we assert that the comment function is callable
    //    and returns a string containing the required items.
    let comment = crate::closure_comment::create_closure_comment(
        &state,
        issue_id,
        "PR merged successfully",
        "All acceptance criteria satisfied",
        "valid-merge-sha-12345",
    )
    .await;

    // Verify the comment contains the required items.
    assert!(comment.contains("PR merged successfully"));
    assert!(comment.contains("All acceptance criteria satisfied"));
    assert!(comment.contains("valid-merge-sha-12345"));
}