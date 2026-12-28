#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{reset_for_test, test_state};
    use crate::db::checkout;
    use std::sync::Arc;

    #[test]
    fn test_issue_merged_and_valid_is_false_for_nonmerged_issue() {
        // Arrange: set up a clean test state and a transaction containing a non-merged issue
        let state = test_state(1).await.unwrap();
        let connection = checkout(&state).await.unwrap();
        let tx = connection.begin().await.unwrap();

        // Use a known issue ID that is not merged (e.g., the fixture's issue)
        let issue_id = 479199; // ISSUE_7919 from the fixture
        let result = crate::issue_service::is_issue_merged_and_valid(&tx, issue_id).await.unwrap();

        // Assert
        assert_eq!(result, false);
    }

    #[test]
    async fn test_issue_merged_and_valid_is_true_for_merged_issue() {
        // Arrange: set up a clean test state and insert two related issues within a transaction
        let state = test_state(1).await.unwrap();
        let connection = checkout(&state).await.unwrap();
        let mut tx = connection.begin().await.unwrap();

        // Insert a target issue (1001) that is not merged
        let target_issue_id = 1001;
        connection
            .execute(
                "INSERT INTO issues (id, thread_id, status, created_at, position, merged_into_issue_id) VALUES (1001, 1, 'unread', NOW(), 1, NULL)",
                &[]
            )
            .await.unwrap();

        // Insert the issue to be tested (1000) that references the target
        let issue_id = 1000;
        connection
            .execute(
                "INSERT INTO issues (id, thread_id, status, created_at, position, merged_into_issue_id) VALUES (1000, 1, 'unread', NOW(), 1, 1001)",
                &[]
            )
            .await.unwrap();

        // Act
        let result = crate::issue_service::is_issue_merged_and_valid(&tx, issue_id).await.unwrap();

        // Assert
        assert_eq!(result, true);
    }

    #[test]
    async fn test_issue_merged_and_valid_is_false_for_merged_into_merged_issue() {
        // Arrange: set up a clean test state and insert three related issues within a transaction
        let state = test_state(1).await.unwrap();
        let connection = checkout(&state).await.unwrap();
        let mut tx = connection.begin().await.unwrap();

        // Insert a target issue (1001) that is itself merged (merged_into_issue_id = 1002)
        let target_issue_id = 1002;
        connection
            .execute(
                "INSERT INTO issues (id, thread_id, status, created_at, position, merged_into_issue_id) VALUES (1002, 1, 'unread', NOW(), 1, NULL)",
                &[]
            )
            .await.unwrap();

        connection
            .execute(
                "INSERT INTO issues (id, thread_id, status, created_at, position, merged_into_issue_id) VALUES (1001, 1, 'unread', NOW(), 1, 1002)",
                &[]
            )
            .await.unwrap();

        // Insert the issue to be tested (1000) that references the merged target
        let issue_id = 1000;
        connection
            .execute(
                "INSERT INTO issues (id, thread_id, status, created_at, position, merged_into_issue_id) VALUES (1000, 1, 'unread', NOW(), 1, 1001)",
                &[]
            )
            .await.unwrap();

        // Act
        let result = crate::issue_service::is_issue_merged_and_valid(&tx, issue_id).await.unwrap();

        // Assert
        assert_eq!(result, false);
    }
}