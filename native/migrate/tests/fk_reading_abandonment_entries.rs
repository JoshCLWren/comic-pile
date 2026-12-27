#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598: reading_abandonment_entries.entry_id is a real foreign key. The
//! entry record is an owned row, so deleting the custom_cbl_entry cascades to
//! it.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const MIGRATION: &str =
    include_str!("../migrations/U1798264011__fk_reading_abandonment_entries.sql");

async fn seed(client: &Client) {
    client
        .batch_execute(
            "CREATE TABLE public.users (id integer PRIMARY KEY);
             CREATE TABLE public.custom_cbl_lists (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
             CREATE TABLE public.custom_cbl_entries (id integer PRIMARY KEY, list_id integer NOT NULL, issue_id integer NOT NULL, position integer NOT NULL, created_at timestamp with time zone NOT NULL);
             CREATE TABLE public.reading_abandonment_operations (id integer PRIMARY KEY, user_id integer NOT NULL, list_id integer NOT NULL);
             CREATE TABLE public.reading_abandonment_entries (
                 id integer PRIMARY KEY,
                 operation_id integer NOT NULL,
                 entry_id integer NOT NULL,
                 previous_skipped boolean NOT NULL,
                 restored_at timestamp with time zone
             );
             COMMENT ON COLUMN public.reading_abandonment_entries.entry_id IS 'legacy: #7598';
             INSERT INTO public.users VALUES (1);
             INSERT INTO public.custom_cbl_lists VALUES (10, 1);
             INSERT INTO public.custom_cbl_entries VALUES (200, 10, 300, 0, NOW());
             INSERT INTO public.reading_abandonment_operations VALUES (100, 1, 10);
             INSERT INTO public.reading_abandonment_entries VALUES (1, 100, 200, false, NULL);",
        )
        .await
        .unwrap();
}

async fn rows(client: &Client) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM public.reading_abandonment_entries",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn owned_entry_cascades_with_comment_cleared() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(rows(&client).await, 1);
    let fk: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c
              WHERE c.conrelid = 'public.reading_abandonment_entries'::regclass
                AND c.conname = 'reading_abandonment_entries_entry_id_fkey'
                AND c.convalidated AND c.confdeltype = 'c'
                AND EXISTS (SELECT 1 FROM pg_index i
                             WHERE i.indrelid = c.conrelid AND i.indisvalid
                               AND i.indkey[0] = c.conkey[1])",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(fk, 1);
    let comment: Option<String> = client
        .query_one(
            "SELECT col_description(a.attrelid, a.attnum) FROM pg_attribute a
              WHERE a.attrelid = 'public.reading_abandonment_entries'::regclass
                AND a.attname = 'entry_id'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(comment, None);

    let err = client
        .batch_execute(
            "INSERT INTO public.reading_abandonment_entries (id, operation_id, entry_id, previous_skipped)
             VALUES (2, 100, 99, false)",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));

    client
        .batch_execute("DELETE FROM public.custom_cbl_entries WHERE id = 200")
        .await
        .unwrap();
    assert_eq!(
        rows(&client).await,
        0,
        "owned entry cascades to the abandonment record"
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
            "INSERT INTO public.reading_abandonment_entries (id, operation_id, entry_id, previous_skipped)
             VALUES (2, 100, 99, false)",
        )
        .await
        .unwrap();
    let before = rows(&client).await;

    let tx = client.transaction().await.unwrap();
    let err = tx.batch_execute(MIGRATION).await.unwrap_err();
    assert!(err
        .as_db_error()
        .unwrap()
        .message()
        .contains("1 entry_id; no rows changed"));
    tx.rollback().await.unwrap();

    assert_eq!(
        rows(&client).await,
        before,
        "no rows changed on failed migration"
    );
    let installed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint
              WHERE conrelid = 'public.reading_abandonment_entries'::regclass
                AND conname = 'reading_abandonment_entries_entry_id_fkey'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(installed, 0);
    drop(client);
    db.drop_database().await;
}
