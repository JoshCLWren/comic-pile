#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598: reading_abandonment_targets.thread_id and issue_id are real foreign
//! keys. A target names the thread or issue that was abandoned; these are
//! owned rows, so deleting the thread or issue cascades to the target record.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const MIGRATION: &str =
    include_str!("../migrations/U1798264013__fk_reading_abandonment_targets.sql");

async fn seed(client: &Client) {
    client
        .batch_execute(
            "CREATE TABLE public.users (id integer PRIMARY KEY);
             CREATE TABLE public.threads (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
             CREATE TABLE public.issues (id integer PRIMARY KEY, thread_id integer NOT NULL REFERENCES public.threads(id) ON DELETE CASCADE);
             CREATE TABLE public.reading_abandonment_operations (id integer PRIMARY KEY, user_id integer NOT NULL, list_id integer NOT NULL);
             CREATE TABLE public.reading_abandonment_targets (
                 id integer PRIMARY KEY,
                 operation_id integer NOT NULL,
                 thread_id integer NOT NULL,
                 issue_id integer,
                 scope varchar(8) NOT NULL,
                 collection_exclusion_id integer,
                 was_active_queue boolean DEFAULT false NOT NULL,
                 restored_at timestamp with time zone
             );
             COMMENT ON COLUMN public.reading_abandonment_targets.thread_id IS 'legacy: #7598';
             COMMENT ON COLUMN public.reading_abandonment_targets.issue_id IS 'legacy: #7598';
             INSERT INTO public.users VALUES (1);
             INSERT INTO public.threads VALUES (10, 1);
             INSERT INTO public.issues VALUES (100, 10);
             INSERT INTO public.reading_abandonment_operations VALUES (100, 1, 10);
             INSERT INTO public.reading_abandonment_targets (id, operation_id, thread_id, issue_id, scope, collection_exclusion_id, was_active_queue, restored_at)
             VALUES (1, 100, 10, 100, 'series', NULL, false, NULL);",
        )
        .await
        .unwrap();
}

async fn rows(client: &Client) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM public.reading_abandonment_targets",
            &[],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test]
async fn owned_references_cascade_with_comments_cleared() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(rows(&client).await, 1);
    let fks: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c
              WHERE c.conrelid = 'public.reading_abandonment_targets'::regclass
                AND c.conname IN (
                    'reading_abandonment_targets_thread_id_fkey',
                    'reading_abandonment_targets_issue_id_fkey')
                AND c.convalidated AND c.confdeltype = 'c'
                AND EXISTS (SELECT 1 FROM pg_index i
                             WHERE i.indrelid = c.conrelid AND i.indisvalid
                               AND i.indkey[0] = c.conkey[1])",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(fks, 2);
    let comments: Vec<Option<String>> = client
        .query(
            "SELECT col_description(a.attrelid, a.attnum)
          FROM pg_attribute a WHERE a.attrelid = 'public.reading_abandonment_targets'::regclass
            AND a.attname IN ('thread_id', 'issue_id') ORDER BY a.attname",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(comments, vec![None, None]);

    // Dangling references are rejected for both columns.
    let err = client
        .batch_execute(
            "INSERT INTO public.reading_abandonment_targets (id, operation_id, thread_id, issue_id, scope)
             VALUES (2, 100, 99, NULL, 'series')",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));
    let err = client
        .batch_execute(
            "INSERT INTO public.reading_abandonment_targets (id, operation_id, thread_id, issue_id, scope)
             VALUES (3, 100, 10, 99, 'issue')",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));

    // Deleting the thread cascades to the target.
    client
        .batch_execute("DELETE FROM public.threads WHERE id = 10")
        .await
        .unwrap();
    assert_eq!(
        rows(&client).await,
        0,
        "owned target cascades with its thread"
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
            "INSERT INTO public.reading_abandonment_targets (id, operation_id, thread_id, issue_id, scope)
             VALUES (2, 100, 99, NULL, 'series')",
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
        .contains("1 thread_id, 0 issue_id; no rows changed"));
    tx.rollback().await.unwrap();

    assert_eq!(
        rows(&client).await,
        before,
        "no rows changed on failed migration"
    );
    let installed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint
              WHERE conrelid = 'public.reading_abandonment_targets'::regclass
                AND conname = 'reading_abandonment_targets_thread_id_fkey'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(installed, 0);
    drop(client);
    db.drop_database().await;
}
