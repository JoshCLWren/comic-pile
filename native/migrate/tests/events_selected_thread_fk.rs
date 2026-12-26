#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598: a roll event's selected series is a real foreign key. The event is
//! reader history, so deleting the series keeps the row and drops the link.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const MIGRATION: &str = include_str!("../migrations/U1798135204__fk_events_selected_thread.sql");

async fn seed(client: &Client) {
    client
        .batch_execute(
            "CREATE TABLE public.threads (id integer PRIMARY KEY);
             CREATE TABLE public.events (
                 id integer PRIMARY KEY, type varchar(50) NOT NULL,
                 selected_thread_id integer, thread_id integer);
             COMMENT ON COLUMN public.events.selected_thread_id IS 'legacy: #7598';
             INSERT INTO public.threads VALUES (10), (20);
             INSERT INTO public.events (id, type, selected_thread_id) VALUES
                 (1, 'roll', 10), (2, 'roll', 20), (3, 'roll', NULL);",
        )
        .await
        .unwrap();
}

async fn selected(client: &Client) -> Vec<(i32, Option<i32>)> {
    client
        .query(
            "SELECT id, selected_thread_id FROM public.events ORDER BY id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
}

#[tokio::test]
async fn deleting_the_selected_series_keeps_the_event_and_drops_the_link() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        selected(&client).await,
        [(1, Some(10)), (2, Some(20)), (3, None)]
    );
    // Validated SET NULL constraint with a leading index on the column.
    let indexed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c
              WHERE c.conrelid = 'public.events'::regclass
                AND c.conname = 'events_selected_thread_id_fkey'
                AND c.convalidated AND c.confdeltype = 'n'
                AND EXISTS (SELECT 1 FROM pg_index i
                             WHERE i.indrelid = c.conrelid AND i.indisvalid
                               AND i.indkey[0] = c.conkey[1])",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(indexed, 1);
    let comment: Option<String> = client
        .query_one(
            "SELECT col_description(a.attrelid, a.attnum) FROM pg_attribute a
              WHERE a.attrelid = 'public.events'::regclass
                AND a.attname = 'selected_thread_id'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(comment, None);

    let err = client
        .batch_execute("INSERT INTO public.events VALUES (4, 'roll', 99, NULL)")
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));

    client
        .batch_execute("DELETE FROM public.threads WHERE id = 10")
        .await
        .unwrap();
    assert_eq!(
        selected(&client).await,
        [(1, None), (2, Some(20)), (3, None)],
        "history row survives, only the link drops"
    );
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn existing_orphans_report_the_count_without_erasing_rows() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.events (id, type, selected_thread_id) VALUES
                 (4, 'roll', 99), (5, 'roll', 98)",
        )
        .await
        .unwrap();
    let before = selected(&client).await;

    let tx = client.transaction().await.unwrap();
    let err = tx.batch_execute(MIGRATION).await.unwrap_err();
    assert!(err
        .as_db_error()
        .unwrap()
        .message()
        .contains("2 selected_thread_id; no rows changed"));
    tx.rollback().await.unwrap();

    assert_eq!(selected(&client).await, before);
    let installed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint
              WHERE conrelid = 'public.events'::regclass
                AND conname = 'events_selected_thread_id_fkey'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(installed, 0);
    drop(client);
    db.drop_database().await;
}
