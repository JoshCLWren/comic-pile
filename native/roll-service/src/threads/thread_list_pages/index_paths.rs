//! Guard both filtered reader paths against losing their owner-scoped index paths.

use super::{
    super::page_statement::{prepare, PageOwner},
    stale_statement, QueueBrowseFilter, QueueCursor, StaleCursor, VerifiedAccessClaims,
};
use crate::{
    db,
    test_support::{index_path::assert_index_path, reset_for_test, test_state},
};

#[tokio::test]
async fn completed_queue_page_uses_reader_indexes() {
    let state = test_state(1).await.expect("local test database");
    // Another test truncating mid-EXPLAIN deadlocks, so share the fixture lock.
    let _guard = reset_for_test(&state).await;
    let mut client = db::checkout(&state).await.expect("test connection");
    let claims =
        VerifiedAccessClaims::for_test("queue-plan-reader", "queue-plan-session", 1_700_000_000);
    let cursor = QueueCursor {
        sort: "title".into(),
        search: "saga".into(),
        browse: QueueBrowseFilter::All,
        tags: Vec::new(),
        values: vec!["Saga".into(), "42".into()],
    };
    for cursor in [None, Some(&cursor)] {
        let owner = PageOwner {
            claims: &claims,
            expected_epoch: claims.expected_epoch().unwrap(),
            preauthenticated: None,
            candidates: Vec::new(),
            upcoming_thread_ids: Vec::new(),
            blocked_thread_ids: Vec::new(),
            tag_ids: Vec::new(),
        };
        let (sql, params) = prepare(
            owner,
            "saga",
            "title",
            25,
            cursor,
            "completed",
            QueueBrowseFilter::All,
        );
        let binds: Vec<_> = params.iter().map(|p| p.as_sql()).collect();
        assert_index_path(
            &mut client,
            &sql,
            &binds,
            &[
                "threads",
                "issues",
                "external_identities",
                "issue_external_identity_mappings",
            ],
        )
        .await
        .expect("completed reader must have index paths");
    }
}

#[tokio::test]
async fn stale_queue_page_uses_reader_indexes() {
    let state = test_state(1).await.expect("local test database");
    // Another test truncating mid-EXPLAIN deadlocks, so share the fixture lock.
    let _guard = reset_for_test(&state).await;
    let mut client = db::checkout(&state).await.expect("test connection");
    let claims =
        VerifiedAccessClaims::for_test("queue-plan-reader", "queue-plan-session", 1_700_000_000);
    let cursor = StaleCursor {
        sort: "created".into(),
        search: "saga".into(),
        days: 30,
        values: vec!["0".into(), "2026-01-01T00:00:00+00:00".into(), "42".into()],
    };
    for cursor in [None, Some(&cursor)] {
        let (sql, params) =
            stale_statement(&claims, "saga", "created", 25, 30, cursor, vec![42, 57]).unwrap();
        let binds: Vec<_> = params.iter().map(|p| p.as_sql()).collect();
        assert_index_path(&mut client, &sql, &binds, &["threads", "issues"])
            .await
            .expect("stale reader must have index paths");
    }
}
