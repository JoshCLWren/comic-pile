#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598: duplicate_issue_ids array becomes a join table with real FKs.

#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{error::SqlState, Client};

const MIGRATION: &str =
    include_str!("../migrations/U1798307135__fk_issue_duplicate_reconciliation_duplicates.sql");

async fn seed(client: &Client) {
    client
        .batch_execute(
            "CREATE TABLE public.users (id integer PRIMARY KEY);
             CREATE TABLE public.threads (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES public.users(id));
             CREATE TABLE public.issues (id integer PRIMARY KEY, thread_id integer NOT NULL REFERENCES public.threads(id));
             CREATE TABLE public.issue_duplicate_reconciliations (
                 id bigserial PRIMARY KEY,
                 user_id integer NOT NULL REFERENCES public.users(id),
                 canonical_issue_id integer NOT NULL REFERENCES public.issues(id),
                 duplicate_issue_ids integer[] NOT NULL,
                 preview_token text NOT NULL,
                 applied_at timestamp with time zone NOT NULL DEFAULT now(),
                 undone_at timestamp with time zone,
                 undo_snapshot jsonb,
                 details jsonb NOT NULL DEFAULT '{}'::jsonb
             );
             COMMENT ON COLUMN public.issue_duplicate_reconciliations.duplicate_issue_ids IS 'legacy: #7598';
             INSERT INTO public.users VALUES (1);
             INSERT INTO public.threads VALUES (10, 1);
             INSERT INTO public.issues VALUES (100, 10), (101, 10), (102, 10);
             INSERT INTO public.issue_duplicate_reconciliations
                 (id, user_id, canonical_issue_id, duplicate_issue_ids, preview_token)
             VALUES (1, 1, 100, ARRAY[101, 102]::integer[], 'tok');",
        )
        .await
        .unwrap();
}

async fn join_rows(client: &Client) -> Vec<(i64, i32)> {
    client
        .query(
            "SELECT reconciliation_id, issue_id
             FROM public.issue_duplicate_reconciliation_duplicate_issues
             ORDER BY reconciliation_id, issue_id",
            &[],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
}

#[tokio::test]
async fn backfills_join_table_and_cascades() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(join_rows(&client).await, vec![(1, 101), (1, 102)]);

    let fk: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c
              WHERE c.conrelid = 'public.issue_duplicate_reconciliation_duplicate_issues'::regclass
                AND c.conname IN (
                    'issue_duplicate_reconciliation_duplicate_issues_reconciliation_fkey',
                    'issue_duplicate_reconciliation_duplicate_issues_issue_fkey'
                )
                AND c.convalidated AND c.confdeltype = 'c'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(fk, 2);

    let indexed: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_index i
              WHERE i.indrelid = 'public.issue_duplicate_reconciliation_duplicate_issues'::regclass
                AND i.indisvalid",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    // primary key + issue_id index
    assert!(indexed >= 2);

    let err = client
        .batch_execute(
            "INSERT INTO public.issue_duplicate_reconciliation_duplicate_issues (reconciliation_id, issue_id)
             VALUES (1, 999)",
        )
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(&SqlState::FOREIGN_KEY_VIOLATION));

    client
        .batch_execute("DELETE FROM public.issues WHERE id = 101")
        .await
        .unwrap();
    assert_eq!(join_rows(&client).await, vec![(1, 102)]);

    client
        .batch_execute("DELETE FROM public.issue_duplicate_reconciliations WHERE id = 1")
        .await
        .unwrap();
    assert_eq!(join_rows(&client).await, Vec::<(i64, i32)>::new());

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn orphan_issue_elements_are_skipped_and_migration_succeeds() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.issue_duplicate_reconciliations
                (id, user_id, canonical_issue_id, duplicate_issue_ids, preview_token)
             VALUES (2, 1, 100, ARRAY[999]::integer[], 'tok2')",
        )
        .await
        .unwrap();
    let before: i64 = client
        .query_one(
            "SELECT count(*) FROM public.issue_duplicate_reconciliations",
            &[],
        )
        .await
        .unwrap()
        .get(0);

    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    // Reconciliation 1 (seed) has valid elements 101/102 which are backfilled;
    // reconciliation 2's only element (999) is an orphan and is skipped.
    assert_eq!(join_rows(&client).await, vec![(1, 101), (1, 102)]);

    let fk: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c
              WHERE c.conrelid = 'public.issue_duplicate_reconciliation_duplicate_issues'::regclass
                AND c.conname IN (
                    'issue_duplicate_reconciliation_duplicate_issues_reconciliation_fkey',
                    'issue_duplicate_reconciliation_duplicate_issues_issue_fkey'
                )
                AND c.convalidated AND c.confdeltype = 'c'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(fk, 2, "FKs installed after migration");

    let after: i64 = client
        .query_one(
            "SELECT count(*) FROM public.issue_duplicate_reconciliations",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(after, before, "reconciliation rows kept");

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn valid_elements_backfilled_orphan_elements_skipped() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    // Reconciliation 2 mixes a valid element (101), an orphan (999) and a NULL.
    client
        .batch_execute(
            "INSERT INTO public.issue_duplicate_reconciliations
                (id, user_id, canonical_issue_id, duplicate_issue_ids, preview_token)
             VALUES (2, 1, 100, ARRAY[101, 999, NULL]::integer[], 'tok2')",
        )
        .await
        .unwrap();

    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();

    // Valid elements are backfilled; orphan and NULL elements are skipped.
    assert_eq!(join_rows(&client).await, vec![(1, 101), (1, 102), (2, 101)]);

    drop(client);
    db.drop_database().await;
}
