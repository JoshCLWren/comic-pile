use super::super::{
    blocked_order_expr, build_threads_sql, cursor_clause, order_expression, QueueBrowseFilter,
};

#[tokio::test]
async fn index_path_active_queue_first_page_avoids_sequential_thread_and_issue_scans() {
    let state = crate::test_support::test_state(1)
        .await
        .expect("local test database");
    let mut conn = crate::db::checkout(&state).await.expect("connection");
    let blocked = blocked_order_expr("$7");
    let order = order_expression("position", &blocked);
    let (cursor, _) = cursor_clause("position", None);
    let sql = build_threads_sql(
        "active",
        &order,
        &cursor,
        &blocked,
        QueueBrowseFilter::All,
        "$8",
    );
    let empty_ids = Vec::<i32>::new();
    crate::test_support::index_path::assert_index_path(
        &mut conn,
        &sql,
        &[
            &"reader",
            &"session",
            &0i64,
            &"",
            &51i64,
            &Some(1i32),
            &empty_ids,
            &empty_ids,
        ],
        &[
            "threads",
            "issues",
            "issue_external_identity_mappings",
            "external_identities",
        ],
    )
    .await
    .unwrap();
}
