#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598: reading_abandonment_operations.anchor_issue_id and list_id are real
//! foreign keys. An operation is owned by its list, so deleting the list
//! cascades to the operation; the branch anchor names an issue, so deleting it
//! cascades to the operation too.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const MIGRATION: &str =
    include_str!("../migrations/U1798264012__fk_reading_abandonment_operations.sql");

async fn seed(client: &Client) {
    client
        .batch_execute(
            "CREATE TABLE public.users (id integer PRIMARY KEY);
             CREATE TABLE public.custom_cbl_lists (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
             CREATE TABLE public.issues (id integer PRIMARY KEY);
             CREATE TABLE public.reading_abandonment_operations (
                 id integer PRIMARY KEY,
                 user_id integer NOT NULL,
                 list_id integer NOT NULL,
                 mode varchar(16) NOT NULL,
                 anchor_issue_id integer,
                 scope_hash varchar(64) NOT NULL,
                 created_at timestamp with time zone NOT NULL
             );
             COMMENT ON COLUMN public.reading_abandonment_operations.anchor_issue_id IS 'legacy: #7598';
             COMMENT ON COLUMN public.reading_abandonment_operations.list_id IS 'legacy: #7598';
             INSERT INTO public.users VALUES (1);
             INSERT INTO public.custom_cbl_lists VALUES (10, 1);
             INSERT INTO public.issues VALUES (100);
             INSERT INTO public.reading_abandonment_operations (id, user_id, list_id, mode, anchor_issue_id, scope_hash, created_at)
             VALUES (100, 1, 10, 'whole_list', NULL, 'abc', NOW());",
        )
        .await
        .unwrap();
}

async fn rows(client: &Client) -> i64 {
    client
        .query_one(
            "SELECT count(*) FROM public.reading_abandonment_operations",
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
              WHERE c.conrelid = 'public.reading_abandonment_operations'::regclass
                AND c.conname IN (
                    'reading_abandonment_operations_anchor_issue_id_fkey',
                    'reading_abandonment_operations_list_id_fkey')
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
          FROM pg_attribute a WHERE a.attrelid = 'public.reading_abandonment_operations'::regclass
            AND a.attname IN ('anchor_issue_id', 'list_id') ORDER BY a.attname",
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
            "INSERT INTO public.reading_abandonment_operations (id, user_id, list_id, mode, anchor_issue_id, scope_hash, created_at)
             VALUES (101, 1, 10, 'whole_list', 99, 'def', NOW())",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));
    let err = client
        .batch_execute(
            "INSERT INTO public.reading_abandonment_operations (id, user_id, list_id, mode, anchor_issue_id, scope_hash, created_at)
             VALUES (102, 1, 99, 'whole_list', NULL, 'def', NOW())",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));

    // Deleting the owner list cascades to the operation.
    client
        .batch_execute("DELETE FROM public.custom_cbl_lists WHERE id = 10")
        .await
        .unwrap();
    assert_eq!(
        rows(&client).await,
        0,
        "owned operation cascades with its list"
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
            "INSERT INTO public.reading_abandonment_operations (id, user_id, list_id, mode, anchor_issue_id, scope_hash, created_at)
             VALUES (101, 1, 99, 'whole_list', NULL, 'def', NOW())",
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
        .contains("0 anchor_issue_id, 1 list_id; no rows changed"));
    tx.rollback().await.unwrap();

    assert_eq!(
        rows(&client).await,
        before,
        "no rows changed on failed migration"
    );
    let installed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint
              WHERE conrelid = 'public.reading_abandonment_operations'::regclass
                AND conname = 'reading_abandonment_operations_list_id_fkey'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(installed, 0);
    drop(client);
    db.drop_database().await;
}
