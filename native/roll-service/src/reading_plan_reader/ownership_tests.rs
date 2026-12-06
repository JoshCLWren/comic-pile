//! Owner scoping for the legacy node projection (#6126).

use super::legacy_steps_from_nodes;

/// A legacy Plan node that references another reader's Issue must not leak
/// that Issue's series, number or read status through the reader projection.
#[tokio::test]
async fn legacy_nodes_never_read_another_owners_issue() {
    let Some(state) = crate::test_support::test_state(2).await else {
        return;
    };
    let _db = crate::test_support::reset_for_test(&state).await;
    let conn = state
        .pool
        .get()
        .await
        .expect("disposable Postgres connection");
    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (1,'reader-owner'),(2,'reader-foreign');
         INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status)
           VALUES (101,2,'Foreign series',1,1,'active');
         INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
           VALUES (201,101,'42','read',NOW(),1);",
    )
    .await
    .expect("owner and foreign issue fixtures");
    let nodes = r#"[{"id":"issue-201","node_type":"issue","ref_id":201,
                     "lane_id":"default","position":0}]"#;
    let steps = legacy_steps_from_nodes(&conn, 1, nodes)
        .await
        .expect("legacy node projection");
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].issue_number, "#201");
    assert_eq!(steps[0].thread_title, "Unknown series");
    assert_eq!(steps[0].thread_id, 0);
    assert_eq!(steps[0].status, "unread");
}
