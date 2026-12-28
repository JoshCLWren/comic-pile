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
use tokio_postgres::Client;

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

async fn join_rows(client: &impl tokio_postgres::GenericClient) -> Vec<(i64, i32)> {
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
async fn migrated_schema_has_only_the_join_table_and_cascades() {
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

    // One cascade/set-null assertion for the #7598 join-table family.
    client
        .batch_execute(
            "INSERT INTO public.users (id, username) VALUES (9001, 'drop-fk-user');
             INSERT INTO public.threads (id, title, issues_remaining, queue_position, status, user_id)
             VALUES (9002, 'series', 2, 0, 'active', 9001);
             INSERT INTO public.issues (id, thread_id, issue_number, status, position)
             VALUES (9003, 9002, '1', 'unread', 0), (9004, 9002, '2', 'unread', 1);
             INSERT INTO public.issue_duplicate_reconciliations
                 (id, user_id, canonical_issue_id, preview_token)
             VALUES (9005, 9001, 9003, 'tok');
             INSERT INTO public.issue_duplicate_reconciliation_duplicate_issues
                 (reconciliation_id, issue_id)
             VALUES (9005, 9004);",
        )
        .await
        .unwrap();
    client
        .batch_execute("DELETE FROM public.issues WHERE id = 9004")
        .await
        .unwrap();
    assert!(
        join_rows(&client).await.is_empty(),
        "issue cascade removes link"
    );
    client
        .batch_execute(
            "INSERT INTO public.issue_duplicate_reconciliation_duplicate_issues
                 (reconciliation_id, issue_id)
             VALUES (9005, 9003);
             DELETE FROM public.issue_duplicate_reconciliations WHERE id = 9005",
        )
        .await
        .unwrap();
    assert!(
        join_rows(&client).await.is_empty(),
        "reconciliation cascade removes link"
    );

    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn drop_refuses_incomplete_backfill_then_succeeds() {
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
    assert!(
        error.to_string().contains("missing from the join table"),
        "unexpected guard error: {error}"
    );
    assert_eq!(
        join_rows(&tx).await,
        vec![(1, 101)],
        "unbackfilled valid elements stopped the drop"
    );
    tx.rollback().await.unwrap();

    // Restore the complete backfill; the drop then reports the discarded
    // NULL/orphan elements and preserves every valid join row.
    client
        .batch_execute(
            "INSERT INTO public.issue_duplicate_reconciliation_duplicate_issues
                 (reconciliation_id, issue_id)
             VALUES (2, 102);",
        )
        .await
        .unwrap();
    let tx = client.transaction().await.unwrap();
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

    drop(client);
    db.drop_database().await;
}
