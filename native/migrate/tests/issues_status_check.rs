#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Issue #7911: the database rejects unknown reading states without rejecting either legal state.
#[allow(dead_code)]
#[path = "support/comicvine.rs"]
mod comicvine;

use tokio_postgres::error::SqlState;

#[tokio::test]
async fn issue_status_is_limited_to_read_and_unread() {
    let db = comicvine::Scratch::create_migrated().await;
    let client = db.client().await;
    client
        .batch_execute(
            "INSERT INTO public.users (id, username) VALUES (79110, 'issue-status-reader');
             INSERT INTO public.threads
                 (id, user_id, title, format, issues_remaining, queue_position, status)
             VALUES (79111, 79110, 'Status test', 'Comic', 1, 1, 'active');",
        )
        .await
        .unwrap();
    let insert = "INSERT INTO public.issues (thread_id, issue_number, status, created_at, position)
                  VALUES (79111, $1, $2, NOW(), $3)";
    for (number, status, position) in [("1", "read", 1_i32), ("2", "unread", 2)] {
        assert_eq!(
            client
                .execute(insert, &[&number, &status, &position])
                .await
                .unwrap(),
            1
        );
    }
    let err = client
        .execute(insert, &[&"3", &"pending", &3_i32])
        .await
        .unwrap_err();
    let error = err.as_db_error().unwrap();
    assert_eq!(error.code(), &SqlState::CHECK_VIOLATION);
    assert_eq!(error.constraint(), Some("ck_issues_status"));
    drop(client);
    db.drop_database().await;
}
