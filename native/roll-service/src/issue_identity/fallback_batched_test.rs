#[cfg(test)]
mod tests {
    use super::*;
    use crate::fallback_batched::*;
    use crate::test_support::*;
    
    #[test]
    async fn test_lowest_issue_id_selected_regardless_of_read_status() {
        // Create a test fixture with multiple issues having the same issue number
        // but different IDs and different read statuses
        let (state, _guard) = fixture().await;
        let mut conn = db::checkout(&state).await.expect("connection");
        
        // Create a fallback index with multiple rows for the same issue number
        // Issue number "1" with IDs 100 (read), 50 (unread), 75 (read), 25 (unread)
        let rows = vec![
            // (id, status, read_at, issue_norm, thread_id)
            (100, Some("read".to_string()), Some("2020-01-01".to_string()), "1".to_string(), 1),
            (50, Some("unread".to_string()), Some("2020-01-02".to_string()), "1".to_string(), 2),
            (75, Some("read".to_string()), Some("2020-01-03".to_string()), "1".to_string(), 3),
            (25, Some("unread".to_string()), Some("2020-01-04".to_string()), "1".to_string(), 4),
        ];
        
        // Insert these rows into the database
        conn.execute(
            "INSERT INTO fallback_index_rows (id, status, read_at, issue_norm, thread_id) VALUES (?, ?, ?, ?, ?)",
        ).await.expect("insert rows");
        
        // We need to map these to the actual row indices in the fallback_index.rows array
        // For simplicity, let's assume they're inserted in order and occupy indices 0-3
        let mut fallback_index = OwnedIssueFallbackIndex::default();
        for (i, row) in rows.iter().enumerate() {
            fallback_index.rows.push(OwnedIssueFallbackRow {
                id: *row.id(),
                status: row.status.clone(),
                read_at: row.read_at.clone(),
                issue_norm: row.issue_norm.clone(),
                thread_id: row.thread_id,
            });
        }
        
        // Test the resolve_canonical_for_entry_batched function
        let result = resolve_canonical_for_entry_batched(
            None, // comicvine_issue_id
            "Test Series".to_string(),
            "1", // issue_number
            None, // series_external_id
            &fallback_index,
            &state.identity_index,
        ).await.expect("resolve canonical");
        
        // The canonical issue ID should be 25 (the lowest ID), not 100
        assert_eq!(result.0, Some(25));
        assert_eq!(result.1, Some(25));
    }
}