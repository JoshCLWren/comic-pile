use super::Conn;

pub(super) async fn assert_compensating_read_keys(conn: &Conn, user_id: i32, operation_id: i64) {
    let rows = conn
        .query(
            "SELECT undo_of_issue_read_operation, context->>'undo_of_issue_read_operation'
             FROM events WHERE user_id = $1 AND type = 'issue_unread' ORDER BY id",
            &[&user_id],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    let expected_json = operation_id.to_string();
    for row in rows {
        assert_eq!(row.get::<_, i64>(0), operation_id);
        assert_eq!(row.get::<_, &str>(1), expected_json);
    }
}
