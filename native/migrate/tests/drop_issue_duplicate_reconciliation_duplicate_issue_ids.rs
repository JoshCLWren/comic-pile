#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598 step 2 of 2: `issue_duplicate_reconciliations.duplicate_issue_ids`
//! is retired once the constrained join table holds every valid element.

#[allow(dead_code)]
#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/local_server.rs"]
mod local_server;
#[path = "support/receipt_scratch.rs"]
mod receipt_scratch;

use receipt_scratch::Scratch;
use tokio_postgres::{Client, GenericClient};

const EXPAND: &str =
    include_str!("../migrations/U1798307135__fk_issue_duplicate_reconciliation_duplicates.sql");
const DROP: &str = include_str!(
    "../migrations/U1798444763__drop_issue_duplicate_reconciliation_duplicate_issue_ids.sql"
);

/// Minimal pre-#7598 shape, matching `fk_issue_duplicate_reconciliation_duplicates`.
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
                 preview_token text NOT NULL
             );
             COMMENT ON COLUMN public.issue_duplicate_reconciliations.duplicate_issue_ids IS 'legacy: #7598';
             INSERT INTO public.users VALUES (1);
             INSERT INTO public.threads VALUES (10, 1);
             INSERT INTO public.issues VALUES (100, 10), (101, 10), (102, 10);",
        )
        .await
        .unwrap();
}

async fn join_rows(client: &impl GenericClient) -> Vec<(i64, i32)> {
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
async fn migrated_schema_has_only_the_join_table() {
    let db = comicvine::Scratch::create_migrated().await;
    let client = db.client().await;

    let legacy_columns: i64 = client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public'
               AND table_name = 'issue_duplicate_reconciliations'
               AND column_name = 'duplicate_issue_ids'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(legacy_columns, 0, "array column is dropped");

    let legacy_markers: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_description d
             JOIN pg_attribute a ON a.attrelid = d.objoid AND a.attnum = d.objsubid
             JOIN pg_class c ON c.oid = d.objoid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = 'public'
               AND c.relname = 'issue_duplicate_reconciliations'
               AND d.description LIKE 'legacy: #7598%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(legacy_markers, 0, "legacy #7598 exemption is removed");

    let fk_count: i64 = client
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
    assert_eq!(fk_count, 2, "both validated CASCADE FKs remain");

    let leading_indexes: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c
              WHERE c.contype = 'f'
                AND c.conrelid = 'public.issue_duplicate_reconciliation_duplicate_issues'::regclass
                AND EXISTS (
                    SELECT 1 FROM pg_index i
                    WHERE i.indrelid = c.conrelid
                      AND (i.indkey::int2[])[0:array_length(c.conkey, 1) - 1] = c.conkey
                )",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(leading_indexes, 2, "both FKs have leading indexes");

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn drop_refuses_incomplete_backfill_then_succeeds_with_cascades() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    seed(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.issue_duplicate_reconciliations
                 (id, user_id, canonical_issue_id, duplicate_issue_ids, preview_token)
             VALUES (1, 1, 100, ARRAY[999, NULL]::integer[], 'tok');",
        )
        .await
        .unwrap();

    let tx = client.transaction().await.unwrap();
    tx.batch_execute(EXPAND).await.unwrap();
    tx.batch_execute("SAVEPOINT before_drop").await.unwrap();
    // Seed valid elements that were never backfilled into the join table.
    tx.batch_execute(
        "INSERT INTO public.issue_duplicate_reconciliation_duplicate_issues
             (reconciliation_id, issue_id)
         VALUES (1, 101);
         INSERT INTO public.issue_duplicate_reconciliations
             (id, user_id, canonical_issue_id, duplicate_issue_ids, preview_token)
         VALUES (2, 1, 100, ARRAY[102]::integer[], 'tok2');",
    )
    .await
    .unwrap();
    let error = tx.batch_execute(DROP).await.unwrap_err();
    let message = error.as_db_error().unwrap().message();
    assert!(
        message.contains("missing from the join table"),
        "unexpected guard error: {message}"
    );
    tx.batch_execute("ROLLBACK TO SAVEPOINT before_drop")
        .await
        .unwrap();
    assert_eq!(
        join_rows(&tx).await,
        Vec::<(i64, i32)>::new(),
        "guard rollback left the join table untouched"
    );

    // Restore the complete backfill; the drop then reports the discarded
    // NULL/orphan elements and preserves every valid join row.
    tx.batch_execute(
        "INSERT INTO public.issue_duplicate_reconciliations
             (id, user_id, canonical_issue_id, duplicate_issue_ids, preview_token)
         VALUES (2, 1, 100, ARRAY[102]::integer[], 'tok2');
         INSERT INTO public.issue_duplicate_reconciliation_duplicate_issues
             (reconciliation_id, issue_id)
         VALUES (1, 101), (2, 102);",
    )
    .await
    .unwrap();
    tx.batch_execute(DROP).await.unwrap();
    let column_count: i64 = tx
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public'
               AND table_name = 'issue_duplicate_reconciliations'
               AND column_name = 'duplicate_issue_ids'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(column_count, 0, "array column dropped");
    assert_eq!(
        join_rows(&tx).await,
        vec![(1, 101), (2, 102)],
        "only valid elements remain in the join table"
    );
    tx.commit().await.unwrap();

    // One cascade/set-null assertion for the #7598 join-table family.
    client
        .batch_execute("DELETE FROM public.issues WHERE id = 102")
        .await
        .unwrap();
    assert_eq!(
        join_rows(&client).await,
        vec![(1, 101)],
        "deleting the issue cascades to its join row only"
    );
    client
        .batch_execute("DELETE FROM public.issue_duplicate_reconciliations WHERE id = 1")
        .await
        .unwrap();
    assert!(
        join_rows(&client).await.is_empty(),
        "deleting the reconciliation cascades to its join rows"
    );

    drop(client);
    db.drop_database().await;
}
