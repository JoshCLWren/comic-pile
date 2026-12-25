#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Exercise the real #7910 migration with PostgreSQL, not a SQL string match.
#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use tokio_postgres::error::SqlState;

const MIGRATION: &str = include_str!("../migrations/U1798096883__events_user_id_not_null.sql");

const TABLE: &str = "CREATE TABLE public.events (
    id integer PRIMARY KEY, type varchar(50) NOT NULL, user_id integer,
    thread_id integer, selected_thread_id integer, issue_id integer,
    source_roll_event_id integer);";

async fn ids(client: &tokio_postgres::Client) -> Vec<i32> {
    client
        .query("SELECT id FROM public.events ORDER BY id", &[])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

#[tokio::test]
async fn removes_only_unlinked_delete_rows_then_requires_an_owner() {
    let db = receipt_scratch::Scratch::create().await;
    let client = db.client().await;
    client.batch_execute(TABLE).await.unwrap();
    client
        .batch_execute(
            "INSERT INTO public.events (id, type, user_id, thread_id) VALUES
                (1, 'roll', 7, NULL), (2, 'delete', 7, NULL), (3, 'delete', NULL, NULL);",
        )
        .await
        .unwrap();

    client.batch_execute(MIGRATION).await.unwrap();
    assert_eq!(ids(&client).await, vec![1, 2]);

    let err = client
        .batch_execute("INSERT INTO public.events (id, type) VALUES (4, 'roll')")
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::NOT_NULL_VIOLATION));
    assert_eq!(err.as_db_error().unwrap().column(), Some("user_id"));
    let err = client
        .batch_execute("UPDATE public.events SET user_id = NULL WHERE id = 1")
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::NOT_NULL_VIOLATION));
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn stops_without_removing_anything_when_another_row_has_no_owner() {
    // Each row has no owner but is not a removable legacy row: another type,
    // or a delete row that still names a thread, issue or source roll.
    for row in [
        "(10, 'roll', NULL, NULL, NULL, NULL)",
        "(10, 'delete', 5, NULL, NULL, NULL)",
        "(10, 'delete', NULL, 5, NULL, NULL)",
        "(10, 'delete', NULL, NULL, 5, NULL)",
        "(10, 'delete', NULL, NULL, NULL, 5)",
    ] {
        let db = receipt_scratch::Scratch::create().await;
        let client = db.client().await;
        client.batch_execute(TABLE).await.unwrap();
        client
            .batch_execute(&format!(
                "INSERT INTO public.events (id, type, thread_id, selected_thread_id,
                     issue_id, source_roll_event_id) VALUES {row},
                     (11, 'delete', NULL, NULL, NULL, NULL);"
            ))
            .await
            .unwrap();

        let err = client.batch_execute(MIGRATION).await.unwrap_err();
        assert_eq!(err.code(), Some(&SqlState::NOT_NULL_VIOLATION), "{row}");
        // The failed file rolls back, so the legacy row 11 is still there.
        assert_eq!(ids(&client).await, vec![10, 11], "{row}");
        drop(client);
        db.drop_database().await;
    }
}
